//! A small, dependency-free CAD viewport built on egui's triangle painter.
//!
//! Geometry and smoothed normals are cached independently of the camera.
//! Solid surfaces are drawn by a software z-buffer (`raster.rs`) into one
//! texture, so intersecting parts are depth-correct. Meshes are capped at
//! `MAX_TRIANGLES`. Wireframe mode, or turning off 正確な奥行き, uses the
//! older back-to-front painter sort. See docs/ARCHITECTURE.md section 6.
//!
//! The 3D print helpers (build plate, fit check, volume, weight, overhang
//! colouring) are in `print_info.rs`.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::collections::hash_map::DefaultHasher;
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, OnceLock, atomic::AtomicBool};

use eframe::egui::{
    self, Align2, Color32, FontId, PointerButton, Pos2, Rect, Sense, Shape, Stroke, Vec2,
};
use nodes::model::{Curve, Mesh, Tree, Value};
use nodes::persistence::{self, ExportReport};
use nodes::print_info::{self, Printer};
use nodes::raster::{Frame, Vertex as RasterVertex};

use crate::{theme, ui_polish};

mod touch_navigation;
use touch_navigation::{TouchFrame, TouchNavigation, TouchSample};
mod context_menu;
pub(crate) use context_menu::ViewportContextAction;
#[path = "viewport/frame_budget.rs"]
mod frame_budget;

mod camera_navigation;
#[path = "viewport_dimensions.rs"]
mod dimensions;
#[cfg(test)]
#[path = "viewport/frame_budget_tests.rs"]
mod frame_budget_tests;
pub(crate) mod gumball;
mod lighting_controls;
#[path = "viewport_orientation.rs"]
mod orientation;
mod pick_index;
mod section_display;
use camera_navigation::{MAX_NAV_SPAN, SelectedCameraAction};

type V3 = [f64; 3];

mod precision_measure;
mod snap_adapter;

/// Largest mesh the depth-correct z-buffer path handles. Above this the
/// preview is decimated and drawn with the same cap.
const MAX_TRIANGLES: usize = 200_000;
/// Keep contiguous triangle order (including the original LOD indices).
const TRIANGLE_BLOCK_SIZE: usize = 64;
const MAX_SEGMENTS: usize = 18_000;
const MAX_POINTS: usize = 6_000;
const MAX_VALUES: usize = 50_000;
const MAX_BOUND_SAMPLES: usize = 200_000;
const MAX_COORDINATE: f64 = 1.0e14;
/// Pixel budget for the z-buffer texture. Above this the supersampling scale
/// is reduced so that large windows keep a usable frame rate.
const MAX_RASTER_PIXELS: usize = 1_500_000;
/// egui refuses (panics on) a texture with a side above the backend's
/// limit. 2048 is egui's default `max_texture_side` and the guaranteed
/// minimum on every wgpu/WebGL2 target, so a tall or wide preview is
/// shrunk to it instead of crashing the frame.
const MAX_RASTER_SIDE: usize = 2048;
/// Dense scenes use a sample-exact micro-triangle LOD in the depth raster.
const LOD_MIN_TRIANGLES: usize = 100_000;
/// Only preflight triangles at most this wide and tall in actual raster pixels.
/// Error budget: zero changed colour/depth/owner samples relative to full detail.
const LOD_MAX_RASTER_EXTENT: f32 = 1.0;
/// Build-plate grid spacing in mm.
const BED_GRID_MM: f64 = 10.0;
const PERSPECTIVE_DISTANCE_SPANS: f64 = 2.0;
const MIN_EYE_DISTANCE_FRACTION: f64 = 0.05;
const MIN_CAMERA_SPAN: f64 = 1.0e-7;
const ZERO_EXTENT_FIT_SPAN: f64 = 1.0;

pub struct PreviewItem {
    pub node_id: u64,
    pub tree: Tree,
    pub selected: bool,
}

/// What a box selection rectangle tests. The drag direction picks the sense:
/// left-to-right wants complete containment, right-to-left accepts a crossing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxSelectSense {
    Contains,
    Intersects,
}

/// How a finished box selection combines with the existing node selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxSelectMode {
    Replace,
    Add,
    Subtract,
}

/// A finished box selection. The viewport hands it to the app, which applies it
/// to `canvas.selected` only for nodes that still exist in the graph (#673).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoxSelection {
    pub nodes: BTreeSet<u64>,
    pub mode: BoxSelectMode,
}

/// Screen-space geometry of one preview node, built once when a box drag starts.
#[derive(Clone, Debug, Default)]
struct ScreenGeometry {
    node_id: u64,
    points: Vec<Pos2>,
    edges: Vec<[Pos2; 2]>,
    triangles: Vec<[Pos2; 3]>,
}

/// An empty primary press on the projection that the user actually saw.
#[derive(Clone, Copy)]
struct EmptyBoxPress {
    position: Pos2,
    projection_hash: u64,
}

/// The live Alt+drag state, tied to the geometry and camera at its start.
struct BoxDrag {
    start: Pos2,
    current: Pos2,
    geometry: Vec<ScreenGeometry>,
    geometry_hash: Option<u64>,
    camera: Camera,
    cancelled: bool,
}

/// What the pointer is over in the preview: a point, a curve/path or a surface (#675).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ElementKind {
    Point,
    Curve,
    Face,
}

impl ElementKind {
    fn label(self) -> &'static str {
        match self {
            Self::Point => "点",
            Self::Curve => "曲線・経路",
            Self::Face => "面",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum HoverStep {
    Hidden,
    Wait(f64),
    Resolve,
    Paint(ElementKind),
}

struct DelayedSelection {
    point: [f32; 2],
    projection: u64,
    since: f64,
    resolved: Option<Option<ElementKind>>,
}

#[derive(Default)]
struct DelayedViewportLabel(Option<DelayedSelection>);

impl DelayedViewportLabel {
    fn step(
        &mut self,
        now: f64,
        key: Option<([f32; 2], u64)>,
        moving: bool,
        dwell: f64,
    ) -> HoverStep {
        let Some((point, projection)) = key.filter(|_| now.is_finite()) else {
            self.0 = None;
            return HoverStep::Hidden;
        };
        let restart = moving
            || self
                .0
                .as_ref()
                .is_none_or(|p| p.point != point || p.projection != projection || now < p.since);
        let p = match (&mut self.0, restart) {
            (Some(p), false) => p,
            (slot, _) => slot.insert(DelayedSelection {
                point,
                projection,
                since: now,
                resolved: None,
            }),
        };
        let left = dwell - (now - p.since);
        if left > 0. {
            return HoverStep::Wait(left);
        }
        match p.resolved {
            None => HoverStep::Resolve,
            Some(None) => HoverStep::Hidden,
            Some(Some(kind)) => HoverStep::Paint(kind),
        }
    }

    fn cache(&mut self, kind: Option<ElementKind>) {
        if let Some(p) = &mut self.0 {
            p.resolved = Some(kind);
        }
    }
}

#[cfg(test)]
#[test]
fn viewport_hover_does_not_probe_until_stationary_and_drops_stale_result() {
    let mut probe = DelayedViewportLabel::default();
    let d = 0.35;
    let key = Some(([15., 20.], 31));
    assert!(matches!(probe.step(0.1, key, true, d), HoverStep::Wait(_)));
    assert!(matches!(probe.step(0.3, key, false, d), HoverStep::Wait(_)));
    assert_eq!(probe.step(0.46, key, false, d), HoverStep::Resolve);
    probe.cache(Some(ElementKind::Point));
    assert_eq!(
        probe.step(0.47, key, false, d),
        HoverStep::Paint(ElementKind::Point)
    );
    assert_eq!(probe.step(0.48, None, false, d), HoverStep::Hidden);
    assert!(matches!(
        probe.step(0.49, key, false, d),
        HoverStep::Wait(_)
    ));
    assert_eq!(probe.step(0.85, key, false, d), HoverStep::Resolve);
    probe.cache(None);
    assert_eq!(probe.step(0.86, key, false, d), HoverStep::Hidden);
    assert!(matches!(
        probe.step(0.87, Some(([15., 20.], 32)), false, d),
        HoverStep::Wait(_)
    ));
}

// Named views contain only the existing camera inputs, not a screen-size-dependent
// Camera, a rendered image, or any geometry.
#[derive(Clone, Copy, Debug, PartialEq)]
struct NamedCamera {
    yaw: f64,
    pitch: f64,
    target: V3,
    span: f64,
    orthographic: bool,
}

impl NamedCamera {
    fn capture(viewport: &Viewport) -> Self {
        Self {
            yaw: viewport.yaw,
            pitch: viewport.pitch,
            target: viewport.target,
            span: viewport.span,
            orthographic: viewport.orthographic,
        }
    }

    fn valid(self) -> bool {
        self.yaw.is_finite()
            && self.pitch.is_finite()
            && self.target.iter().all(|v| v.is_finite())
            && (MIN_CAMERA_SPAN..=MAX_NAV_SPAN).contains(&self.span)
    }

    fn projection_name(self) -> &'static str {
        if self.orthographic {
            "正投影"
        } else {
            "透視投影"
        }
    }
}

const MAX_NAMED_VIEWS: usize = 64;
const MAX_VIEW_NAME_CHARS: usize = 80;

#[derive(Default)]
struct NamedViews {
    entries: Vec<(String, NamedCamera)>,
    selected: Option<usize>,
    input: String,
    notice: Option<&'static str>,
}

impl NamedViews {
    fn checked_name(&self, except: Option<usize>) -> Result<String, &'static str> {
        let name = self.input.trim();
        if name.is_empty()
            || name.chars().count() > MAX_VIEW_NAME_CHARS
            || name.chars().any(char::is_control)
        {
            return Err("名前は1〜80文字で入力してください。");
        }
        if self
            .entries
            .iter()
            .enumerate()
            .any(|(i, (existing, _))| Some(i) != except && existing == name)
        {
            return Err("同じ名前のビューがあります。");
        }
        Ok(name.to_owned())
    }

    fn selected_index(&self) -> Result<usize, &'static str> {
        self.selected
            .filter(|&i| i < self.entries.len())
            .ok_or("ビューを選択してください。")
    }

    fn register(&mut self, camera: NamedCamera) -> Result<(), &'static str> {
        let name = self.checked_name(None)?;
        if self.entries.len() >= MAX_NAMED_VIEWS {
            return Err("ビューは64件まで登録できます。");
        }
        if !camera.valid() {
            return Err("現在のカメラ状態を登録できません。");
        }
        self.selected = Some(self.entries.len());
        self.entries.push((name, camera));
        self.input.clear();
        Ok(())
    }

    fn recall(&self) -> Option<NamedCamera> {
        let camera = self.entries.get(self.selected_index().ok()?)?.1;
        camera.valid().then_some(camera)
    }

    fn update(&mut self, camera: NamedCamera) -> Result<(), &'static str> {
        let index = self.selected_index()?;
        if !camera.valid() {
            return Err("現在のカメラ状態を登録できません。");
        }
        self.entries[index].1 = camera;
        Ok(())
    }

    fn rename(&mut self) -> Result<(), &'static str> {
        let index = self.selected_index()?;
        let name = self.checked_name(Some(index))?;
        self.entries[index].0 = name;
        self.input.clear();
        Ok(())
    }

    fn delete(&mut self) -> Result<(), &'static str> {
        let index = self.selected_index()?;
        self.entries.remove(index);
        // Do not silently select the next view after deleting this one.
        self.selected = None;
        Ok(())
    }

    fn show(&mut self, ui: &mut egui::Ui, current: NamedCamera) -> Option<NamedCamera> {
        ui.label("開いている作品の一時ビューです。作品ファイルには保存されません。");
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.input)
                    .hint_text("ビュー名")
                    .desired_width(110.0),
            );
            if ui.small_button("登録").clicked() {
                self.notice = Some(match self.register(current) {
                    Ok(()) => "ビューを登録しました。",
                    Err(message) => message,
                });
            }
        });

        let label = match self.selected.and_then(|i| self.entries.get(i)) {
            Some((name, camera)) => format!("{name}（{}）", camera.projection_name()),
            None => String::from("ビューを選択"),
        };
        let before = self.selected;
        egui::ComboBox::from_id_salt("named-camera-views")
            .selected_text(label)
            .show_ui(ui, |ui| {
                for (i, (name, camera)) in self.entries.iter().enumerate() {
                    ui.selectable_value(
                        &mut self.selected,
                        Some(i),
                        format!("{name}（{}）", camera.projection_name()),
                    );
                }
            });
        if self.selected != before {
            self.notice = None;
        }

        let mut recall = None;
        let enabled = self.selected_index().is_ok();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(enabled, egui::Button::new("呼び出し").small())
                .clicked()
            {
                recall = self.recall();
                self.notice = Some(if recall.is_some() {
                    "ビューを呼び出しました。"
                } else {
                    "ビューを呼び出せませんでした。"
                });
            }
            if ui
                .add_enabled(enabled, egui::Button::new("更新").small())
                .on_hover_text("選択ビューを現在のカメラ状態で置き換えます")
                .clicked()
            {
                self.notice = Some(match self.update(current) {
                    Ok(()) => "ビューを更新しました。",
                    Err(message) => message,
                });
            }
            if ui
                .add_enabled(enabled, egui::Button::new("名前変更").small())
                .on_hover_text("選択ビューの名前を入力欄の名前に変更します")
                .clicked()
            {
                self.notice = Some(match self.rename() {
                    Ok(()) => "ビュー名を変更しました。",
                    Err(message) => message,
                });
            }
            if ui
                .add_enabled(enabled, egui::Button::new("削除").small())
                .clicked()
            {
                self.notice = Some(match self.delete() {
                    Ok(()) => "ビューを削除しました。",
                    Err(message) => message,
                });
            }
        });
        if let Some(notice) = self.notice {
            ui.label(notice);
        }
        recall
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SceneDiagnostics {
    pub triangles: usize,
    pub segments: usize,
    pub points: usize,
}

pub struct Viewport {
    pub wireframe: bool,
    pub show_grid: bool,
    /// Visibility of the colored floor axes when the world grid is visible.
    show_floor_axes: bool,
    /// Session-only visibility of the screen-space XYZ orientation indicator.
    show_orientation_axes: bool,
    pub auto_rotate: bool,
    /// `true` is parallel (orthographic) projection, the default. `false` is perspective.
    pub orthographic: bool,
    /// Build plate drawn under the model. `Printer::Off` draws the normal grid.
    pub printer: Printer,
    /// Build volume used by `Printer::Custom`, in mm.
    pub custom_bed: V3,
    /// Colour faces steeper than `overhang_limit_deg` in orange.
    pub overhang_preview: bool,
    pub overhang_limit_deg: f64,
    dimension_axes: [bool; 3],
    show_orientation_cube: bool,
    /// Use the z-buffer for solid surfaces (on by default).
    pub accurate_depth: bool,
    lighting: lighting_controls::LightingPanel,
    /// Control net of the ケージ編集 node being edited (set by the app every frame).
    pub cage_overlay: Option<crate::cage_edit::CageOverlay>,
    /// Picks and drags on the cage since the app last took them.
    pub cage_events: Vec<crate::cage_edit::CageEvent>,
    pub(crate) gumball: gumball::Gumball,
    yaw: f64,
    pitch: f64,
    target: V3,
    span: f64,
    named_views: NamedViews,
    last_size: Vec2,
    geometry_hash: Option<u64>,
    selection_hash: Option<u64>,
    /// The shared item list the scene was last built from. While the caller hands over the
    /// same allocation, the per-frame fingerprint of every value is skipped. Holding the Arc
    /// keeps the allocation alive, so pointer equality cannot be a reused address.
    last_items: Option<Arc<Vec<PreviewItem>>>,
    snap: snap_adapter::ViewportSnap,
    scene: Scene,
    section: section_display::Settings,
    // Derived display primitives only; the original scene owns metrics and source geometry.
    section_scene: Option<(u64, section_display::Plane, Scene)>,
    generation: u64,
    projected: Option<Projection>,
    // One selection-index worker per viewport, including across projection replacements.
    pick_build_busy: Arc<AtomicBool>,
    first_fit: bool,
    fit_requested: bool,
    selected_camera_request: Option<(BTreeSet<u64>, SelectedCameraAction)>,
    zoom_speed: f64,
    texture: Option<egui::TextureHandle>,
    /// Name of the point, curve/path or surface under a still pointer (#675).
    hover: DelayedViewportLabel,
    /// A press eligible to become an Alt+drag only on the same projection.
    empty_box_press: Option<EmptyBoxPress>,
    /// Live Alt+drag rectangle (#673).
    box_drag: Option<BoxDrag>,
    /// Finished box selection waiting for the app to take it.
    pending_box_selection: Option<BoxSelection>,
    /// Captured source-node ID for an open right-click popup. Never a CAD object ID.
    context_target: Option<u64>,
    pending_context_selection: Option<u64>,
    pending_context_action: Option<(u64, ViewportContextAction)>,
    /// The app clears this while a newer evaluation is pending. A stale scene
    /// must never start or apply a box selection.
    pub box_select_enabled: bool,
    precision_measure: precision_measure::PrecisionMeasure,
    touch_navigation: TouchNavigation,
    frame_budget: frame_budget::FrameBudget,
    /// Set by the app before painting; search and modal controls take priority.
    pub keyboard_orbit_enabled: bool,
    #[cfg(test)]
    cache_work: CacheWork,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            wireframe: false,
            show_grid: true,
            show_floor_axes: true,
            show_orientation_axes: true,
            auto_rotate: false,
            orthographic: true,
            printer: Printer::Off,
            custom_bed: [200.0; 3],
            overhang_preview: false,
            overhang_limit_deg: 45.0,
            dimension_axes: [false; 3],
            show_orientation_cube: false,
            accurate_depth: true,
            lighting: lighting_controls::LightingPanel::default(),
            cage_overlay: None,
            cage_events: Vec::new(),
            gumball: gumball::Gumball::default(),
            yaw: -PI / 3.0,
            pitch: 0.48,
            target: [0.0; 3],
            span: 140.0,
            named_views: NamedViews::default(),
            last_size: Vec2::new(700.0, 600.0),
            geometry_hash: None,
            selection_hash: None,
            last_items: None,
            snap: snap_adapter::ViewportSnap::default(),
            scene: Scene::default(),
            section: section_display::Settings::default(),
            section_scene: None,
            generation: 0,
            projected: None,
            pick_build_busy: Arc::new(AtomicBool::new(false)),
            first_fit: true,
            fit_requested: false,
            selected_camera_request: None,
            zoom_speed: 1.0,
            texture: None,
            hover: DelayedViewportLabel::default(),
            empty_box_press: None,
            box_drag: None,
            pending_box_selection: None,
            context_target: None,
            pending_context_selection: None,
            pending_context_action: None,
            box_select_enabled: true,
            precision_measure: precision_measure::PrecisionMeasure::default(),
            touch_navigation: TouchNavigation::default(),
            frame_budget: frame_budget::FrameBudget::default(),
            keyboard_orbit_enabled: true,
            #[cfg(test)]
            cache_work: CacheWork::default(),
        }
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct CacheWork {
    pub scene_builds: usize,
    pub diagnostic_attempts: usize,
    pub completed_diagnostics: usize,
}

#[cfg(test)]
#[derive(Debug)]
pub(crate) struct CacheState {
    pub work: CacheWork,
    pub triangles: usize,
    pub selected_triangles: usize,
    pub has_bounds: bool,
    pub camera: [f64; 6],
}

/// CPU timings for the opt-in stock frame benchmark. Parts nested inside
/// `project` are subtracted from its wall time to keep the phases disjoint.
#[cfg(test)]
#[derive(Clone, Copy, Default, serde::Serialize)]
pub(crate) struct PreviewPhases {
    pub scene_ms: f64,
    stats_ms: f64,
    pub projection_ms: f64,
    pub raster_ms: f64,
    pub upload_ms: f64,
    conversion_ms: f64,
}

#[cfg(test)]
thread_local! {
    static PREVIEW_PHASES: std::cell::Cell<Option<PreviewPhases>> = const { std::cell::Cell::new(None) };
    /// Opt-in digest of the last raster image, pick owners and owner nodes.
    static PREVIEW_DIGEST: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// Opt-in digest of each completed CPU raster frame, so two builds can prove
/// identical pixels and pick buffers on the same stock scenes.
#[cfg(test)]
pub(crate) fn start_preview_digest() {
    PREVIEW_DIGEST.set(Some(0));
}

#[cfg(test)]
pub(crate) fn finish_preview_digest() -> u64 {
    PREVIEW_DIGEST.take().expect("preview digest started")
}

#[cfg(test)]
impl PreviewPhases {
    pub(crate) fn start() {
        PREVIEW_PHASES.set(Some(Self::default()));
    }

    pub(crate) fn finish() -> Self {
        let mut phases = PREVIEW_PHASES.take().expect("preview phase timer started");
        phases.projection_ms -= phases.raster_ms + phases.conversion_ms;
        phases.upload_ms += phases.conversion_ms;
        phases
    }

    fn mark() -> Option<std::time::Instant> {
        PREVIEW_PHASES.get().map(|_| std::time::Instant::now())
    }

    fn record(start: Option<std::time::Instant>, field: impl FnOnce(&mut Self) -> &mut f64) {
        if let Some(start) = start {
            Self::add(start.elapsed(), field);
        }
    }

    fn add(elapsed: std::time::Duration, field: impl FnOnce(&mut Self) -> &mut f64) {
        PREVIEW_PHASES.with(|slot| {
            let mut phases = slot.get().expect("preview phase timer started");
            *field(&mut phases) += elapsed.as_secs_f64() * 1e3;
            slot.set(Some(phases));
        });
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    min: V3,
    max: V3,
}

impl Bounds {
    fn point(p: V3) -> Self {
        Self { min: p, max: p }
    }

    fn include(&mut self, p: V3) {
        for (i, value) in p.iter().enumerate() {
            self.min[i] = self.min[i].min(*value);
            self.max[i] = self.max[i].max(*value);
        }
    }

    fn center(self) -> V3 {
        mul(add(self.min, self.max), 0.5)
    }

    /// Conservative screen bounds for the existing camera, including its
    /// clamped perspective projection. Never reject uncertain/nonfinite bounds.
    fn offscreen(self, camera: Camera, rect: Rect) -> bool {
        let corners = self.corners();
        if !camera.perspective {
            let projected = corners.map(|p| camera.project(p));
            return projected.iter().all(|p| p.x.is_finite() && p.y.is_finite())
                && !Rect::from_points(&projected).intersects(rect);
        }

        // A perspective AABB's projected corners alone are insufficient when
        // the eye-distance clamp crosses it. Bound numerator and positive scale
        // independently; their extrema occur at world-box corners.
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for p in corners {
            let relative = sub(p, camera.target);
            let values = [
                dot(relative, camera.right),
                dot(relative, camera.up),
                camera.scale_at(p),
            ];
            if values.iter().any(|v| !v.is_finite()) || values[2] <= 0.0 {
                return false;
            }
            for (i, value) in values.into_iter().enumerate() {
                lo[i] = lo[i].min(value);
                hi[i] = hi[i].max(value);
            }
        }
        let projected: [Pos2; 4] = std::array::from_fn(|i| {
            let v = if i & 1 == 0 { lo } else { hi };
            let scale = if i & 2 == 0 { lo[2] } else { hi[2] };
            Pos2::new(
                camera.center.x + (v[0] * scale) as f32,
                camera.center.y - (v[1] * scale) as f32,
            )
        });
        projected.iter().all(|p| p.x.is_finite() && p.y.is_finite())
            && !Rect::from_points(&projected).intersects(rect)
    }

    fn corners(self) -> [V3; 8] {
        std::array::from_fn(|i| {
            [
                if i & 1 == 0 { self.min[0] } else { self.max[0] },
                if i & 2 == 0 { self.min[1] } else { self.max[1] },
                if i & 4 == 0 { self.min[2] } else { self.max[2] },
            ]
        })
    }
}

struct WorldTriangle {
    p: [V3; 3],
    normals: [V3; 3],
    /// Unit face normal from the winding order, as used by the overhang node.
    face: V3,
    /// Lies on the mesh's lowest Z (the build plate); never an overhang.
    plate: bool,
    node_id: u64,
    selected: bool,
}

struct WorldSegment {
    a: V3,
    b: V3,
    node_id: u64,
    selected: bool,
    /// Own colour (G-code path preview). None = the normal curve colour.
    color: Option<[u8; 3]>,
}

struct WorldPoint {
    p: V3,
    node_id: u64,
    selected: bool,
}

#[derive(Default)]
struct Scene {
    triangles: Vec<WorldTriangle>,
    triangle_blocks: Vec<Bounds>,
    segments: Vec<WorldSegment>,
    points: Vec<WorldPoint>,
    bounds: Option<Bounds>,
    total_triangles: usize,
    reduced: bool,
    invalid: usize,
    /// Print check of the same trees (`persistence::mesh_stats`). Built only when
    /// the geometry changes, never per camera move.
    report: Option<ExportReport>,
    // Keep source allocations alive so a new Arc cannot reuse a cached pointer.
    mesh_sources: Vec<Arc<Mesh>>,
    curve_sources: Vec<Arc<Curve>>,
}

impl Scene {
    fn rebuild_triangle_blocks(&mut self) {
        self.triangle_blocks.clear();
        if self.triangles.len() < TRIANGLE_BLOCK_SIZE {
            return;
        }
        self.triangle_blocks
            .reserve(self.triangles.len().div_ceil(TRIANGLE_BLOCK_SIZE));
        for chunk in self.triangles.chunks(TRIANGLE_BLOCK_SIZE) {
            let mut bounds = Bounds::point(chunk[0].p[0]);
            for triangle in chunk {
                for point in triangle.p {
                    bounds.include(point);
                }
            }
            self.triangle_blocks.push(bounds);
        }
    }

    fn preview_warning(&self) -> Option<&'static str> {
        match (self.reduced, self.invalid > 0) {
            (true, true) => Some("簡略表示中・表示できない面や座標あり"),
            (true, false) => Some("表示の上限により簡略化しています"),
            (false, true) => Some("表示できない面・座標を除外しました"),
            (false, false) => None,
        }
    }

    fn include(&mut self, p: V3) {
        if !valid(p) {
            return;
        }
        if let Some(bounds) = &mut self.bounds {
            bounds.include(p);
        } else {
            self.bounds = Some(Bounds::point(p));
        }
    }
}

struct PickTriangle {
    p: [Pos2; 3],
    node_id: u64,
}

struct PickSegment {
    a: Pos2,
    b: Pos2,
    node_id: u64,
}

struct PickPoint {
    p: Pos2,
    node_id: u64,
}

type PickResult = Option<(u64, ElementKind)>;

struct Projection {
    hash: u64,
    reduced_shading: bool,
    /// `true` when the solid surfaces are in `image`, not in `under`.
    raster: bool,
    rect: Rect,
    raster_size: [usize; 2],
    image: Option<egui::ColorImage>,
    /// Drawn before the surfaces: background grid, bed, shadow, sorted surfaces.
    under: Vec<Shape>,
    /// Drawn after the surfaces: wires, curves, points, box edges.
    over: Vec<Shape>,
    // Raster owners are one-based indices into raster_nodes. Keep fallback
    // triangle hits only for the painter mode; raster selection is O(1).
    raster_owners: Vec<u32>,
    raster_nodes: Vec<u64>,
    triangles: Arc<Vec<PickTriangle>>,
    segments: Arc<Vec<PickSegment>>,
    points: Arc<Vec<PickPoint>>,
    pick_indices: Arc<OnceLock<pick_index::PickIndices>>,
    // Exact-position memo, including misses, scoped to this immutable projection.
    last_pick: Cell<Option<(Pos2, PickResult)>>,
}

/// Which colour a surface triangle gets.
#[derive(Clone, Copy)]
enum SurfaceKind {
    Normal,
    Selected,
    Overhang,
}

/// What the build plate and model box look like this frame.
#[derive(Clone, Copy, PartialEq)]
struct BedPlan {
    volume: V3,
    /// XY centre of the bed: the model's bounding-box centre.
    center: [f64; 2],
    /// Z of the bed surface: the model's lowest point.
    ground: f64,
    fits: bool,
    exceeding: [bool; 3],
}

#[derive(Clone, Copy, PartialEq)]
struct Camera {
    right: V3,
    up: V3,
    eye: V3,
    target: V3,
    scale: f64,
    center: Pos2,
    perspective: bool,
    /// Eye distance from the target, in mm. Used only when `perspective`.
    distance: f64,
}

impl Camera {
    fn min_eye_distance(self) -> f64 {
        self.distance * MIN_EYE_DISTANCE_FRACTION
    }

    /// Distance from the eye to `p`, clamped to stay positive.
    fn eye_distance(self, p: V3) -> f64 {
        (self.distance - self.depth(p)).max(self.min_eye_distance())
    }

    /// Screen scale for `p`: 1 in parallel projection, larger when closer.
    fn scale_at(self, p: V3) -> f64 {
        if self.perspective {
            self.scale * self.distance / self.eye_distance(p)
        } else {
            self.scale
        }
    }

    fn project(self, p: V3) -> Pos2 {
        let relative = sub(p, self.target);
        let scale = self.scale_at(p);
        Pos2::new(
            self.center.x + (dot(relative, self.right) * scale) as f32,
            self.center.y - (dot(relative, self.up) * scale) as f32,
        )
    }

    fn depth(self, p: V3) -> f64 {
        dot(sub(p, self.target), self.eye)
    }

    /// Larger is nearer. Reciprocal depth is linear in screen space in the
    /// ordinary perspective region; the clamped region has constant scale.
    /// Continue the key affinely there, rather than giving every near face
    /// the same key and hiding a closer face behind the first submitted one.
    fn key(self, p: V3) -> f64 {
        if self.perspective {
            let distance = self.distance - self.depth(p);
            let minimum = self.min_eye_distance();
            if distance < minimum {
                // Match both value and slope at the clamp boundary. This is
                // still the existing clamped projection, not a new clip plane.
                (2.0 - distance / minimum) / minimum
            } else {
                1.0 / distance
            }
        } else {
            self.depth(p)
        }
    }
}

fn orbit_key_delta(key: egui::Key, modifiers: egui::Modifiers) -> Option<[f64; 2]> {
    if modifiers.alt || modifiers.mac_cmd || (modifiers.command && !modifiers.ctrl) {
        return None;
    }
    let step = if modifiers.ctrl {
        5_f64
    } else if modifiers.shift {
        90_f64
    } else {
        15_f64
    }
    .to_radians();
    match key {
        egui::Key::ArrowLeft => Some([step, 0.]),
        egui::Key::ArrowRight => Some([-step, 0.]),
        egui::Key::ArrowUp => Some([0., step]),
        egui::Key::ArrowDown => Some([0., -step]),
        _ => None,
    }
}

impl Viewport {
    #[cfg(test)]
    pub(crate) fn test_cache_state(&self) -> CacheState {
        CacheState {
            work: self.cache_work,
            triangles: self.scene.triangles.len(),
            selected_triangles: self.scene.triangles.iter().filter(|t| t.selected).count(),
            has_bounds: self.scene.bounds.is_some(),
            camera: [
                self.yaw,
                self.pitch,
                self.span,
                self.target[0],
                self.target[1],
                self.target[2],
            ],
        }
    }

    /// The print-check report shown in the viewport overlay.
    #[cfg(test)]
    pub(crate) fn test_report(&self) -> Option<&ExportReport> {
        self.scene.report.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn test_pick_point(&self) -> Option<Pos2> {
        let projection = self.projected.as_ref()?;
        if let Some(point) = projection.triangles.iter().find_map(|t| {
            let a = t.p[1] - t.p[0];
            let b = t.p[2] - t.p[0];
            ((a.x * b.y - a.y * b.x).abs() > 4.).then(|| t.p[0] + (a + b) / 3.)
        }) {
            return Some(point);
        }
        // Raster mode keeps no triangle list: map the first owned pixel back to screen space.
        let [w, h] = projection.raster_size;
        let index = projection
            .raster_owners
            .iter()
            .position(|&owner| owner != 0)?;
        let (x, y) = (index % w.max(1), index / w.max(1));
        Some(Pos2::new(
            projection.rect.min.x + (x as f32 + 0.5) * projection.rect.width() / w.max(1) as f32,
            projection.rect.min.y + (y as f32 + 0.5) * projection.rect.height() / h.max(1) as f32,
        ))
    }

    /// Screen position of a world point under the last rendered camera.
    #[cfg(test)]
    pub(crate) fn test_project(&self, p: V3) -> Option<Pos2> {
        let rect = self.projected.as_ref()?.rect;
        Some(self.camera(rect).project(p))
    }

    /// The rectangle the viewport occupied on the last frame.
    #[cfg(test)]
    pub(crate) fn test_viewport_rect(&self) -> Option<Rect> {
        self.projected.as_ref().map(|projection| projection.rect)
    }

    /// Screen bounds of one node's current drawable geometry.
    #[cfg(test)]
    pub(crate) fn test_node_screen_rect(&self, node_id: u64) -> Option<Rect> {
        let rect = self.projected.as_ref()?.rect;
        let camera = self.camera(rect);
        let mut bounds: Option<Rect> = None;
        let mut include = |p: Pos2| {
            let point = Rect::from_min_max(p, p);
            bounds = Some(bounds.map_or(point, |b| b.union(point)));
        };
        let scene = self.display_scene();
        for triangle in &scene.triangles {
            if triangle.node_id == node_id {
                for p in triangle.p {
                    include(camera.project(p));
                }
            }
        }
        for segment in &scene.segments {
            if segment.node_id == node_id {
                include(camera.project(segment.a));
                include(camera.project(segment.b));
            }
        }
        for point in &scene.points {
            if point.node_id == node_id {
                include(camera.project(point.p));
            }
        }
        bounds
    }

    /// Take the last finished box selection, if any (#673).
    pub fn take_box_selection(&mut self) -> Option<BoxSelection> {
        self.pending_box_selection.take()
    }

    pub fn take_context_selection(&mut self) -> Option<u64> {
        self.pending_context_selection.take()
    }

    pub fn take_context_action(&mut self) -> Option<(u64, ViewportContextAction)> {
        self.pending_context_action.take()
    }

    /// O(1) read of retained scene counts; not a GPU/presentation measurement.
    pub(crate) fn scene_diagnostics(&self) -> Option<SceneDiagnostics> {
        self.geometry_hash.map(|_| SceneDiagnostics {
            triangles: self.scene.triangles.len(),
            segments: self.scene.segments.len(),
            points: self.scene.points.len(),
        })
    }

    /// Fill the remaining UI area and return the picked geometry's source node.
    /// Plain-slice entry point; the app uses `show_shared`.
    #[cfg(test)]
    pub fn show(&mut self, ui: &mut egui::Ui, items: &[PreviewItem]) -> Option<u64> {
        self.show_snapshot(ui, Some(items), false, ui_polish::hover_labels_enabled())
    }

    /// Same as `show`, for an item list the caller keeps between frames. The same `Arc` is
    /// known to hold the same data, so the scene is neither fingerprinted nor rebuilt.
    pub fn show_shared(&mut self, ui: &mut egui::Ui, items: &Arc<Vec<PreviewItem>>) -> Option<u64> {
        self.show_shared_snapshot(ui, items, false)
    }

    /// Only embedded previews with an ancestor ScrollArea use this route.
    /// A wheel that actually changes this camera is not also passed to that scroll area.
    pub(crate) fn show_shared_owning_wheel(
        &mut self,
        ui: &mut egui::Ui,
        items: &Arc<Vec<PreviewItem>>,
    ) -> Option<u64> {
        self.show_shared_snapshot(ui, items, true)
    }

    fn show_shared_snapshot(
        &mut self,
        ui: &mut egui::Ui,
        items: &Arc<Vec<PreviewItem>>,
        own_wheel: bool,
    ) -> Option<u64> {
        let unchanged = self
            .last_items
            .as_ref()
            .is_some_and(|last| Arc::ptr_eq(last, items));
        let picked = self.show_snapshot_with_wheel(
            ui,
            Some(items.as_slice()),
            unchanged,
            ui_polish::hover_labels_enabled(),
            own_wheel,
        );
        self.last_items = Some(Arc::clone(items));
        picked
    }

    /// Keep the completed scene while another evaluation is pending. Camera
    /// controls remain live, but old geometry cannot issue selection requests.
    pub fn show_previous(&mut self, ui: &mut egui::Ui) -> Option<u64> {
        self.show_snapshot(ui, None, false, false)
    }

    fn keyboard_orbit(&mut self, ui: &egui::Ui, response: &egui::Response) {
        let blocked = !self.keyboard_orbit_enabled
            || !ui.is_enabled()
            || egui::Popup::is_any_open(ui.ctx())
            || ui.ctx().memory(|m| m.top_modal_layer().is_some());
        if blocked {
            if response.has_focus() {
                response.surrender_focus();
            }
            return;
        }
        if response.clicked_by(PointerButton::Primary) {
            response.request_focus();
        }
        if !response.has_focus() || response.dragged() || self.box_drag.is_some() {
            return;
        }
        ui.ctx().memory_mut(|m| {
            m.set_focus_lock_filter(
                response.id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    ..Default::default()
                },
            );
        });
        self.apply_orbit_events(ui);
    }

    fn apply_orbit_events(&mut self, ui: &egui::Ui) {
        ui.input_mut(|input| {
            if input.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::WindowFocused(false) | egui::Event::Ime(_)
                )
            }) {
                return;
            }
            input.events.retain(|event| {
                let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                else {
                    return true;
                };
                let Some([yaw, pitch]) = orbit_key_delta(*key, *modifiers) else {
                    return true;
                };
                self.yaw = (self.yaw + yaw) % TAU;
                self.pitch = (self.pitch + pitch).clamp(-FRAC_PI_2, FRAC_PI_2);
                false
            });
        });
    }

    fn show_snapshot(
        &mut self,
        ui: &mut egui::Ui,
        items: Option<&[PreviewItem]>,
        unchanged: bool,
        labels_enabled: bool,
    ) -> Option<u64> {
        self.show_snapshot_with_wheel(ui, items, unchanged, labels_enabled, false)
    }

    fn show_snapshot_with_wheel(
        &mut self,
        ui: &mut egui::Ui,
        items: Option<&[PreviewItem]>,
        unchanged: bool,
        labels_enabled: bool,
        own_wheel: bool,
    ) -> Option<u64> {
        // Accept a completed snapshot even if a temporarily tiny viewport cannot
        // paint it; the caller can then safely record which revision is installed.
        if let Some(items) = items
            && !unchanged
        {
            #[cfg(test)]
            let start = PreviewPhases::mark();
            self.ensure_scene(items);
            #[cfg(test)]
            PreviewPhases::record(start, |phase| &mut phase.scene_ms);
        }
        self.refresh_section();
        let rect = ui.available_rect_before_wrap();
        if rect.width() < 2.0 || rect.height() < 2.0 {
            // A temporarily collapsed pane still observes real focus loss.
            // Don't discard a completed measurement or an ordinary resize.
            if ui.input(|i| {
                !i.focused
                    || i.events
                        .iter()
                        .any(|event| matches!(event, egui::Event::WindowFocused(false)))
            }) {
                self.precision_measure
                    .validate_capture(self.generation, false);
            }
            self.hover.0 = None;
            self.empty_box_press = None;
            self.box_drag = None;
            self.gumball.suspend();
            self.touch_navigation.cancel();
            // The previous frame's projection must not remain interactive while
            // the surface is minimized or collapsed. Scene geometry is retained.
            self.projected = None;
            self.context_target = None;
            self.pending_context_selection = None;
            self.pending_context_action = None;
            return None;
        }
        // The embedded command preview cannot take keyboard orbit while its
        // modal is open. Don't take a Tab stop and immediately surrender it:
        // doing that prevents Tab from ever reaching the command controls.
        let surface_sense = if own_wheel {
            Sense::click_and_drag().difference(Sense::FOCUSABLE)
        } else {
            Sense::click_and_drag()
        };
        let response = ui.allocate_rect(rect, surface_sense);
        let cube_rect = self
            .show_orientation_cube
            .then(|| orientation::region(rect))
            .flatten();
        let cube_response = cube_rect
            .map(|area| ui.interact(area, response.id.with("orientation-cube"), surface_sense));
        let cube_engaged = cube_response.as_ref().is_some_and(|cube| {
            cube.is_pointer_button_down_on() || cube.dragged() || cube.clicked()
        });
        let cube_input = cube_engaged || cube_response.as_ref().is_some_and(|cube| cube.hovered());
        if let (Some(area), Some(cube)) = (cube_rect, cube_response.as_ref())
            && cube.clicked_by(PointerButton::Primary)
            && let Some(pointer) = cube.interact_pointer_pos()
            && let Some(look) = orientation::hit(area, self.camera(rect), pointer)
        {
            let framed = self.framed_bounds();
            (self.yaw, self.pitch) = orientation::angles(look);
            self.preserve_framing(framed);
            self.auto_rotate = false;
            self.projected = None;
        }
        self.resize_camera(rect.size());
        self.keyboard_orbit(ui, &response);
        if self.first_fit && self.scene.bounds.is_some() {
            self.fit_cached();
            self.first_fit = false;
        }
        if self.fit_requested {
            self.fit_cached();
            self.fit_requested = false;
        }

        let gumball_available = items.is_some()
            && self.box_select_enabled
            && self.cage_overlay.is_none()
            && self.box_drag.is_none();
        let interaction_camera = self.camera(rect);
        let gumball_used =
            self.gumball
                .interact(ui, &response, interaction_camera, gumball_available);
        self.apply_selected_camera_request(items.is_some() && self.box_select_enabled);

        let pointer = ui.input(|i| i.pointer.hover_pos());
        // egui reports native touches in addition to emulated pointer events.
        // Capture the gesture once, before wheel, selection and orbit routing.
        let transform = ui.ctx().layer_transform_from_global(response.layer_id);
        let local = |p: Pos2| transform.map_or(p, |t| t * p);
        let touch_frame = ui.input(|i| {
            let focus_lost = i
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::WindowFocused(false)));
            TouchFrame {
                now: i.time,
                focused: i.focused && !focus_lost,
                enabled: self.cage_overlay.is_none(),
                can_start: response.hovered() || response.is_pointer_button_down_on(),
                any_touches: i.any_touches(),
                primary_down: i.pointer.primary_down(),
                // A complete, very short two-contact gesture may be coalesced
                // into one input batch, leaving no MultiTouchInfo at all.
                coalesced: i
                    .events
                    .iter()
                    .filter(|event| {
                        matches!(
                            event,
                            egui::Event::Touch {
                                phase: egui::TouchPhase::Start,
                                ..
                            }
                        )
                    })
                    .take(2)
                    .count()
                    == 2,
                sample: i.multi_touch().map(|info| {
                    let center = local(info.center_pos);
                    TouchSample {
                        started_at: info.start_time,
                        start: local(info.start_pos),
                        center,
                        translation: center - local(info.center_pos - info.translation_delta),
                        zoom: info.zoom_delta,
                        fingers: info.num_touches,
                    }
                }),
            }
        });
        let focused = touch_frame.focused;
        let touch = self.touch_navigation.step(rect, touch_frame);
        if let Some(motion) = touch.motion {
            // Move the old focal-plane anchor to the new two-finger center.
            if motion.zoom != 1.0 {
                self.zoom_by(rect, motion.zoom, Some(motion.anchor));
            }
            if motion.pan != Vec2::ZERO {
                self.pan_by_screen(rect, motion.pan);
            }
        }
        if touch.block_pointer {
            self.empty_box_press = None;
            self.pending_box_selection = None;
            if let Some(drag) = &mut self.box_drag {
                drag.cancelled = true;
            }
        }
        let mut consumed_scroll = [false; 2];
        if response.hovered()
            && (!own_wheel || ui.rect_contains_pointer(response.interact_rect))
            && !touch.block_pointer
            && !gumball_used
            && !cube_input
        {
            let options = ui.ctx().options(|options| options.input_options);
            let preset = ui_polish::nav_preset();
            let wheel = ui.input(|input| Self::wheel_zoom(input, options));
            if let Some((factor, from_center)) = wheel {
                if ui_polish::scroll_action(preset, from_center) == ui_polish::NavAction::Pan {
                    let scroll = ui.input(|i| i.smooth_scroll_delta);
                    if scroll.x.is_finite() && scroll.y.is_finite() {
                        let before = self.target;
                        self.pan_by_screen(rect, scroll);
                        if own_wheel && before != self.target {
                            consumed_scroll = [scroll.x != 0.0, scroll.y != 0.0];
                        }
                    }
                } else {
                    let before = self.span;
                    self.zoom_by(rect, factor, if from_center { None } else { pointer });
                    consumed_scroll[1] = own_wheel && before != self.span;
                }
            } else if preset == ui_polish::NavPreset::Trackpad {
                // wheel_zoom intentionally tests vertical scroll only. A
                // horizontal-only trackpad swipe still moves the view.
                let scroll = ui.input(|i| i.smooth_scroll_delta);
                if scroll.x.is_finite() && scroll.y.is_finite() && scroll.x.abs() > 0.01 {
                    let before = self.target;
                    self.pan_by_screen(rect, scroll);
                    if own_wheel && before != self.target {
                        consumed_scroll = [true, scroll.y != 0.0];
                    }
                }
            }
            // Trackpad pinch zooms about the cursor. A Ctrl+scroll already zoomed above.
            let modified_wheel = wheel.is_some_and(|(_, from_center)| from_center);
            if preset == ui_polish::NavPreset::Trackpad && !modified_wheel {
                let pinch = f64::from(ui.input(|i| i.zoom_delta()));
                if pinch.is_finite() && pinch > 0.0 && (pinch - 1.0).abs() > 1.0e-4 {
                    self.zoom_by(rect, pinch, pointer);
                }
            }
            if response.double_clicked() {
                self.fit_cached();
            }
        }

        // Click-and-drag waits for the click threshold. On the first drag
        // frame, include movement accumulated before the threshold was crossed.
        let delta = if response.drag_started() {
            response
                .total_drag_delta()
                .unwrap_or_else(|| response.drag_delta())
        } else {
            response.drag_delta()
        };
        let shift = ui.input(|i| i.modifiers.shift);
        let ctrl = ui.input(|i| i.modifiers.command || i.modifiers.ctrl);
        let (alt, primary_down) = ui.input(|i| (i.modifiers.alt, i.pointer.primary_down()));
        let was_capturing = self.precision_measure.capturing();
        let scene_input_available = focused
            && !touch.block_pointer
            && self.box_select_enabled
            && items.is_some()
            && self.cage_overlay.is_none()
            && !gumball_used;
        let box_available = scene_input_available && !cube_input;
        // Passive hover still reserves the cube's screen region, but doesn't
        // change the view or invalidate a measurement already in progress.
        self.precision_measure
            .validate_capture(self.generation, scene_input_available && !cube_engaged);
        // Click-and-drag waits for movement. Confirm the press against the
        // projection that was already drawn, not a rebuilt or missing cache
        // on the later frame when the drag threshold is crossed.
        if !primary_down || !box_available {
            self.empty_box_press = None;
        } else {
            let primary_press = ui.input(|i| {
                i.events.iter().rev().find_map(|event| match event {
                    egui::Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: true,
                        ..
                    } => Some(*pos),
                    _ => None,
                })
            });
            if primary_press.is_some() || self.empty_box_press.is_some() {
                let scale = raster_scale(rect, ui.ctx().pixels_per_point());
                let hash = self.projection_hash(rect, ui.visuals().dark_mode, scale);
                if let Some(position) = primary_press {
                    let position = ui
                        .ctx()
                        .layer_transform_from_global(response.layer_id)
                        .map_or(position, |transform| transform * position);
                    let known_empty = response.is_pointer_button_down_on()
                        && rect.contains(position)
                        && self.projected.as_ref().is_some_and(|p| p.hash == hash)
                        && self.pick(position).is_none();
                    self.empty_box_press = known_empty.then_some(EmptyBoxPress {
                        position,
                        projection_hash: hash,
                    });
                } else {
                    self.empty_box_press = self
                        .empty_box_press
                        .filter(|press| press.projection_hash == hash);
                }
            }
        }
        // Cage editing: picks and Ctrl+drags go to the cage, not the camera.
        let mut cage_used = false;
        if !gumball_used
            && !cube_input
            && let Some(overlay) = &self.cage_overlay
        {
            if touch.block_pointer {
                // Finish a pre-existing drag, but never send a synthetic
                // click or geometry delta from a multi-touch gesture.
                if !overlay.moving.is_empty() && (response.drag_stopped() || !primary_down) {
                    self.cage_events.push(crate::cage_edit::CageEvent::DragEnd);
                }
            } else {
                let camera = self.camera(rect);
                let project = move |p: V3| camera.project(p);
                let view = crate::cage_edit::View {
                    project: &project,
                    right: camera.right,
                    up: camera.up,
                    scale: camera.scale,
                };
                cage_used = overlay.interact(&response, ctrl, shift, &view, &mut self.cage_events);
            }
        }
        // Alt+drag from empty space starts a selection rectangle (#673). A node
        // or cage handle under the press keeps its existing drag behaviour.
        if self.box_drag.is_none()
            && box_available
            && alt
            && response.drag_started_by(PointerButton::Primary)
            && let Some(press) = self.empty_box_press.take()
            && let Some(current) = response.interact_pointer_pos()
        {
            let camera = self.camera(rect);
            self.box_drag = Some(BoxDrag {
                start: press.position,
                current,
                geometry: screen_geometry(self.display_scene(), camera),
                geometry_hash: self.geometry_hash,
                camera,
                cancelled: false,
            });
            self.pending_box_selection = None;
        }
        if let Some(drag) = &mut self.box_drag
            && let Some(current) = response.interact_pointer_pos()
        {
            drag.current = current;
        }
        let box_drag_active = self.box_drag.is_some();
        let cage_drag = self.cage_overlay.is_some() && ctrl;
        // The drag's meaning comes from the navigation preset (see `ui_polish::drag_action`).
        let drag = ui_polish::drag_action(
            ui_polish::nav_preset(),
            ui_polish::DragInput {
                primary: response.dragged_by(PointerButton::Primary),
                middle: response.dragged_by(PointerButton::Middle),
                secondary: response.dragged_by(PointerButton::Secondary),
                shift,
            },
        );
        match drag.filter(|_| !touch.block_pointer) {
            Some(ui_polish::NavAction::Pan)
                if !cube_input && !cage_used && !box_drag_active && !gumball_used =>
            {
                self.pan_by_screen(rect, delta)
            }
            Some(ui_polish::NavAction::Orbit)
                if !cube_input && !cage_used && !cage_drag && !box_drag_active && !gumball_used =>
            {
                self.orbit_by_screen(delta);
            }
            _ => {}
        }

        if self.auto_rotate
            && !response.dragged()
            && !box_drag_active
            && !gumball_used
            && !touch.block_pointer
        {
            let dt = ui.input(|i| i.stable_dt.min(0.05));
            self.advance_yaw(f64::from(dt) * 0.24);
            ui.ctx().request_repaint();
        }

        let dark = ui.visuals().dark_mode;
        let painter = ui.painter_at(rect);
        painter.add(background(rect, dark));

        let (now, editing) = ui.input(|i| {
            (
                i.time,
                (i.pointer.any_down() && i.pointer.delta() != Vec2::ZERO)
                    || (response.hovered()
                        && (i.smooth_scroll_delta != Vec2::ZERO
                            || (i.zoom_delta() - 1.0).abs() > 1e-4)),
            )
        });
        let active = !self.scene.triangles.is_empty()
            && (editing || response.dragged() || self.auto_rotate || items.is_none());
        self.frame_budget.update(now, active);
        if let Some(delay) = self.frame_budget.recovery_delay(now, active) {
            ui.ctx().request_repaint_after(delay);
        }

        let camera = self.camera(rect);
        let scale = raster_scale(rect, ui.ctx().pixels_per_point());
        let projection_hash = self.projection_hash(rect, dark, scale);
        // Do not throw away an already complete full-quality projection just
        // to downgrade its shading. Apply reduced shading to the next rebuild.
        // Once idle, a reduced cached projection is rebuilt once at full quality.
        // The geometry hash used by press/box selection never depends on shading.
        if self.projected.as_ref().is_none_or(|p| {
            p.hash != projection_hash || (p.reduced_shading && !self.frame_budget.reduced())
        }) {
            let started = std::time::Instant::now();
            #[cfg(test)]
            let start = PreviewPhases::mark();
            let mut projection = self.project(camera, rect, scale, dark, projection_hash);
            #[cfg(test)]
            PreviewPhases::record(start, |phase| &mut phase.projection_ms);
            if let Some(image) = projection.image.take() {
                #[cfg(test)]
                let start = PreviewPhases::mark();
                self.upload(ui.ctx(), image);
                #[cfg(test)]
                PreviewPhases::record(start, |phase| &mut phase.upload_ms);
            }
            self.projected = Some(projection);
            if self.frame_budget.observe_full_since(started) && active {
                ui.ctx().request_repaint();
            }
        }
        if let Some(projection) = &self.projected {
            painter.extend(projection.under.iter().cloned());
            // Retain the texture allocation for future visible frames, but
            // never paint an old surface after a fully culled frame.
            if let Some(texture) = self
                .texture
                .as_ref()
                .filter(|_| projection.raster && !projection.raster_nodes.is_empty())
            {
                painter.image(
                    texture.id(),
                    rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            painter.extend(projection.over.iter().cloned());
        }
        if let Some(overlay) = &self.cage_overlay {
            let project = move |p: V3| camera.project(p);
            let view = crate::cage_edit::View {
                project: &project,
                right: camera.right,
                up: camera.up,
                scale: camera.scale,
            };
            overlay.paint(&painter, &view, dark);
        }
        if gumball_available {
            self.gumball.paint(&painter, camera, rect);
        }
        // The raw release can precede another click in the same input batch.
        // Only commit a uniquely attributable release, in the same local
        // coordinate system as the captured press and the drawn rectangle.
        let stopped = box_drag_active && response.drag_stopped_by(PointerButton::Primary);
        let release_signal = stopped
            || (box_drag_active
                && ui.input(|i| {
                    i.events.iter().any(|event| {
                        matches!(
                            event,
                            egui::Event::PointerButton {
                                button: PointerButton::Primary,
                                pressed: false,
                                ..
                            }
                        )
                    })
                }));
        let release = if stopped && !primary_down {
            ui.input(|i| unique_box_release(&i.events))
                .map(|(pos, modifiers)| {
                    let pos = ui
                        .ctx()
                        .layer_transform_from_global(response.layer_id)
                        .map_or(pos, |transform| transform * pos);
                    (pos, modifiers)
                })
                .filter(|(pos, _)| pos.x.is_finite() && pos.y.is_finite())
        } else {
            None
        };
        if let Some(drag) = &mut self.box_drag {
            let alt_held = release.map_or(alt, |(_, modifiers)| modifiers.alt);
            drag.cancelled |= !box_available
                || !alt_held
                || (release_signal && release.is_none())
                || drag.geometry_hash != self.geometry_hash
                || drag.camera != camera;
        }
        if let Some(drag) = self
            .box_drag
            .as_ref()
            .filter(|drag| !drag.cancelled && release.is_none())
        {
            let area = Rect::from_two_pos(drag.start, drag.current).intersect(rect);
            let sense = box_select_sense(drag.start, drag.current);
            let count = box_selects_nodes(&drag.geometry, area, sense).len();
            paint_box_selection(
                &painter,
                rect,
                area,
                sense,
                box_select_mode(shift, ctrl),
                count,
            );
        }
        // Keep ownership of a cancelled gesture until the button is up, so a
        // cancelled selection cannot turn into an orbit or pan mid-drag.
        if (release.is_some() || !primary_down)
            && let Some(drag) = self.box_drag.take()
            && let Some((end, modifiers)) = release
        {
            let area = Rect::from_two_pos(drag.start, end).intersect(rect);
            if !drag.cancelled && (area.width() >= 3.0 || area.height() >= 3.0) {
                let sense = box_select_sense(drag.start, end);
                self.pending_box_selection = Some(BoxSelection {
                    nodes: box_selects_nodes(&drag.geometry, area, sense),
                    mode: box_select_mode(modifiers.shift, modifiers.command || modifiers.ctrl),
                });
            }
        }

        // Quiet context only. Controls live in the parent panel (`controls`).
        let muted = if dark {
            Color32::from_rgb(153, 176, 185)
        } else {
            Color32::from_rgb(96, 118, 129)
        };
        let ink = if dark {
            Color32::from_rgb(219, 234, 238)
        } else {
            Color32::from_rgb(47, 68, 78)
        };
        let projection_label = format!(
            "{}  ·  mm  ·  {}",
            if self.orthographic {
                "正投影"
            } else {
                "透視"
            },
            self.snap.status(ctrl)
        );
        let caption = self.section.plane().map_or_else(
            || projection_label.clone(),
            |plane| format!("{projection_label}  ·  {}", plane.caption()),
        );
        painter.text(
            rect.min + Vec2::new(14.0, 12.0),
            Align2::LEFT_TOP,
            caption,
            FontId::proportional(10.0),
            muted,
        );
        self.paint_print_info(&painter, rect, dark, ink, muted);
        if items.is_some() && self.box_select_enabled {
            if response.hovered()
                && !ui.ctx().wants_keyboard_input()
                && ui.input(|i| i.key_pressed(egui::Key::Escape))
            {
                self.precision_measure.clear();
            }
            self.precision_measure.paint(&painter, rect, camera, ink);
        }
        if self.dimension_axes.iter().any(|&shown| shown)
            && let Some(bounds) = self.model_box()
        {
            dimensions::paint(
                &painter,
                rect,
                bounds,
                self.dimension_axes,
                dark,
                cube_rect,
                |p| camera.project(p),
            );
        }
        if self
            .projected
            .as_ref()
            .is_some_and(|projection| projection.reduced_shading)
            && !self.scene.triangles.is_empty()
        {
            painter.text(
                rect.right_top() + Vec2::new(-14.0, 12.0),
                Align2::RIGHT_TOP,
                "操作中：陰影を簡略化",
                FontId::proportional(10.0),
                muted,
            );
        }

        if self.scene.bounds.is_none() {
            let center = rect.center();
            painter.circle_stroke(
                center - Vec2::new(0.0, 28.0),
                22.0,
                Stroke::new(1.2_f32, muted.gamma_multiply(0.35)),
            );
            painter.line_segment(
                [
                    center + Vec2::new(-9.0, -28.0),
                    center + Vec2::new(9.0, -28.0),
                ],
                Stroke::new(1.3_f32, muted),
            );
            painter.line_segment(
                [
                    center + Vec2::new(0.0, -37.0),
                    center + Vec2::new(0.0, -19.0),
                ],
                Stroke::new(1.3_f32, muted),
            );
            painter.text(
                center + Vec2::new(0.0, 13.0),
                Align2::CENTER_CENTER,
                "ここに形が現れます",
                FontId::proportional(16.0),
                ink,
            );
            painter.text(
                center + Vec2::new(0.0, 39.0),
                Align2::CENTER_CENTER,
                "形状ノードを追加し、出力をつないでみましょう",
                FontId::proportional(11.5),
                muted,
            );
        }

        if self.section.plane().is_some()
            && self.scene.bounds.is_some()
            && self.display_scene().bounds.is_none()
        {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "断面に残る表示形状がありません",
                FontId::proportional(14.0),
                muted,
            );
        }

        let help = if self.keyboard_orbit_enabled && response.has_focus() {
            if rect.width() > 330. {
                "矢印で回転 15° · Shift 90° · Ctrl 5°"
            } else {
                "矢印で回転 · Shift / Ctrl"
            }
        } else if rect.width() > 900.0 {
            "ドラッグで回転   ·   Shift＋ドラッグで移動   ·   ホイールで拡大   ·   Alt＋ドラッグ：矩形選択（左→右=完全包含 / 右→左=交差）"
        } else if rect.width() > 620.0 {
            "ドラッグで回転   ·   Shift＋ドラッグで移動   ·   Alt＋ドラッグ：矩形選択（左→右=包含 / 右→左=交差）"
        } else {
            "回転：ドラッグ   移動：Shift＋ドラッグ   Alt＋ドラッグ：矩形選択"
        };
        painter.text(
            Pos2::new(rect.min.x + 17.0, rect.max.y - 16.0),
            Align2::LEFT_BOTTOM,
            help,
            FontId::proportional(10.0),
            muted,
        );
        if self.show_orientation_axes {
            self.paint_axes(&painter, rect, camera, dark);
        }
        if let Some(area) = cube_rect {
            orientation::paint(&painter, area, camera, ui.visuals(), pointer);
        }

        // Probe the current projection once, not the previous scene on every
        // moving frame. show_previous has no live items and is never labeled.
        let (now, moving, blocked) = ui.input(|i| {
            (
                i.time,
                i.pointer.delta() != Vec2::ZERO,
                i.pointer.any_down()
                    || i.pointer.any_pressed()
                    || i.smooth_scroll_delta != Vec2::ZERO
                    || (i.zoom_delta() - 1.0).abs() > 1e-4,
            )
        });
        let key = pointer
            .filter(|_| {
                items.is_some()
                    && focused
                    && self.box_select_enabled
                    && labels_enabled
                    && focused
                    && !box_drag_active
                    && response.hovered()
                    && !cube_input
                    && !response.dragged()
                    && !blocked
                    && !touch.block_pointer
                    && !self.auto_rotate
                    && !gumball_used
                    && self.cage_overlay.is_none()
            })
            .map(|p| ([p.x, p.y], projection_hash));
        // Start the selection-only worker during pointer dwell, before the
        // eventual hover probe. A moving/dragging pointer does not queue work.
        if key.is_some() && !moving {
            self.request_pick_index();
        }
        match self
            .hover
            .step(now, key, moving, ui_polish::HOVER_LABEL_DELAY)
        {
            HoverStep::Wait(left) => ui
                .ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(left)),
            HoverStep::Resolve => {
                let at = pointer.unwrap();
                let kind = self.element_at(at).map(|(_, kind)| kind);
                self.hover.cache(kind);
                if let Some(kind) = kind {
                    theme::paint_hover_label(&painter, at, kind.label());
                }
            }
            HoverStep::Paint(kind) => {
                theme::paint_hover_label(&painter, pointer.unwrap(), kind.label())
            }
            HoverStep::Hidden => {}
        }

        // Snap hints are a separate opt-in query, never a replacement for
        // element_at/pick, or a source of graph edits. Do not advertise stale
        // geometry while an evaluation, a drag or camera motion is in flight.
        let mut measurement_hit = None;
        let measuring = self.precision_measure.capturing();
        let measuring_click = measuring && response.clicked_by(PointerButton::Primary);
        let measurement_release = if measuring_click {
            let to_local = ui.ctx().layer_transform_from_global(response.layer_id);
            ui.input(|i| {
                let mut releases = i.events.iter().filter_map(|event| match event {
                    egui::Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: false,
                        modifiers,
                    } => Some((*pos, *modifiers)),
                    _ => None,
                });
                let (p, modifiers) = releases.next()?;
                if releases.next().is_some() {
                    return None;
                }
                let at = to_local.map_or(p, |transform| transform * p);
                (at.x.is_finite() && at.y.is_finite() && rect.contains(at))
                    .then_some((at, modifiers))
            })
        } else {
            None
        };
        // Use the location and modifiers from the same release event: egui's
        // interaction position can already contain a later pointer move.
        let (snap_cursor, snap_ctrl) = if measuring_click {
            (
                measurement_release.map(|(pos, _)| pos),
                measurement_release
                    .is_some_and(|(_, modifiers)| modifiers.ctrl || modifiers.command),
            )
        } else {
            (pointer, ctrl)
        };
        if self.snap.enabled_for(snap_ctrl)
            && focused
            && (response.hovered() || measurement_release.is_some())
            && !response.dragged()
            && !blocked
            && !self.auto_rotate
            && self.cage_overlay.is_none()
            && let Some(items) = items
            && let Some(cursor) = snap_cursor
        {
            let grid = snap_adapter::grid_for(self, camera);
            if let Some(hit) = self.snap.resolve(snap_adapter::SnapFrame {
                scene: &self.scene,
                items,
                geometry_hash: self.geometry_hash,
                camera,
                cursor,
                grid,
                section: self.section.plane(),
            }) {
                let pos = Pos2::new(hit.screen[0] as f32, hit.screen[1] as f32);
                if rect.contains(pos) {
                    measurement_hit = Some(precision_measure::CaptureHit {
                        position: hit.position,
                        approximate: hit.approximate,
                        // The XY/build-plate grid is not part of the sectioned model.
                        section_exempt: hit.kind == nodes::object_snap::SnapKind::Grid,
                    });
                    let color = ui.visuals().selection.stroke.color;
                    painter.circle_stroke(pos, 5.0, Stroke::new(1.5_f32, color));
                    theme::paint_hover_label(
                        &painter,
                        pos,
                        &format!(
                            "{}{}  [{}, {}, {}] mm",
                            if hit.approximate { "近似 " } else { "" },
                            hit.kind.label(),
                            hit.position[0],
                            hit.position[1],
                            hit.position[2]
                        ),
                    );
                }
            }
        }

        if let Some(message) = self.display_scene().preview_warning() {
            painter.text(
                Pos2::new(rect.min.x + 17.0, rect.max.y - 36.0),
                Align2::LEFT_BOTTOM,
                message,
                FontId::proportional(10.0),
                if dark {
                    Color32::from_rgb(235, 190, 116)
                } else {
                    Color32::from_rgb(156, 105, 36)
                },
            );
        }

        // Capture a single right-click source from the *current rendered pick*.
        // No geometry or persistent CAD object is changed by opening this menu.
        let menu_enabled = self.box_select_enabled
            && items.is_some()
            && self.cage_overlay.is_none()
            && !box_drag_active
            && focused;
        if !menu_enabled {
            self.context_target = None;
        } else if response.secondary_clicked()
            && !cube_input
            && !touch.block_pointer
            && !gumball_used
        {
            let point = if response.long_touched() {
                // Touch menus have no physical secondary-button release.
                response.interact_pointer_pos()
            } else {
                let to_local = ui.ctx().layer_transform_from_global(response.layer_id);
                ui.input(|input| {
                    let mut releases = input.events.iter().filter_map(|event| match event {
                        egui::Event::PointerButton {
                            pos,
                            button: PointerButton::Secondary,
                            pressed: false,
                            ..
                        } => Some(*pos),
                        _ => None,
                    });
                    let raw = releases.next()?;
                    if releases.next().is_some() {
                        return None;
                    }
                    let point = to_local.map_or(raw, |transform| transform * raw);
                    (point.x.is_finite() && point.y.is_finite()).then_some(point)
                })
            };
            self.context_target = point.and_then(|at| self.pick(at));
            self.pending_context_selection = self.context_target;
        }
        let target = self.context_target;
        response.context_menu(|ui| {
            if let Some(id) = target.filter(|id| {
                menu_enabled
                    && items.is_some_and(|items| items.iter().any(|item| item.node_id == *id))
            }) {
                if let Some(action) = context_menu::show(ui, id) {
                    self.pending_context_action = Some((id, action));
                }
            } else {
                ui.label("操作できる表示形状がありません");
            }
        });

        // Clear only the axes actually handled by the camera, after the rest
        // of this viewport has observed its wheel gesture and before the
        // enclosing scroll area processes input after rendering its body.
        if consumed_scroll[0] || consumed_scroll[1] {
            ui.input_mut(|input| {
                if consumed_scroll[0] {
                    input.smooth_scroll_delta.x = 0.0;
                }
                if consumed_scroll[1] {
                    input.smooth_scroll_delta.y = 0.0;
                }
            });
        }

        // The app already rejects stale IDs; avoid even issuing a pick when
        // displaying an adopted old result or processing a focus-loss batch.
        if cage_used
            || box_drag_active
            || gumball_used
            || cube_input
            || touch.block_pointer
            || !focused
            || !self.box_select_enabled
            || items.is_none()
        {
            return None;
        }
        // Explicit measurement mode consumes only primary click gestures; a
        // missing, stale or disabled snap never falls through into selection.
        if was_capturing && response.clicked() {
            if measuring_click
                && !response.double_clicked_by(PointerButton::Primary)
                && measurement_release.is_some_and(|(_, modifiers)| !modifiers.alt)
            {
                self.precision_measure
                    .capture_hit(measurement_hit, self.generation);
            }
            return None;
        }
        if response.clicked() && !response.double_clicked() {
            // A later move in the same frame isn't where the user picked.
            let release = if response.clicked_by(PointerButton::Primary) {
                let to_local = ui.ctx().layer_transform_from_global(response.layer_id);
                ui.input(|input| {
                    let mut releases = input.events.iter().filter_map(|event| match event {
                        egui::Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed: false,
                            ..
                        } => Some(*pos),
                        _ => None,
                    });
                    let pos = releases.next()?;
                    // egui reports a click for the frame, not which raw release
                    // qualified. Multiple releases can include a later drag.
                    releases
                        .next()
                        .is_none()
                        .then(|| to_local.map_or(pos, |transform| transform * pos))
                })
            } else {
                None
            };
            if let Some(p) = release.or_else(|| response.interact_pointer_pos()) {
                return self.pick(p);
            }
        }
        None
    }

    pub fn fit(&mut self, items: &[PreviewItem]) {
        self.ensure_scene(items);
        self.fit_previous();
    }

    pub fn fit_previous(&mut self) {
        self.fit_cached();
        self.first_fit = self.scene.bounds.is_none();
    }

    /// Invalidate a result superseded while the viewport was not being shown.
    pub fn clear(&mut self) {
        self.precision_measure.clear();
        self.empty_box_press = None;
        self.context_target = None;
        self.pending_context_selection = None;
        self.pending_context_action = None;
        self.ensure_scene(&[]);
    }

    /// Set the application-wide display preference on a fresh viewport.
    pub fn with_view_cube(mut self, shown: bool) -> Self {
        self.show_orientation_cube = shown;
        self
    }

    pub fn view_cube_enabled(&self) -> bool {
        self.show_orientation_cube
    }

    pub fn set_view(&mut self, view: &str) {
        let framed = self.framed_bounds();
        self.auto_rotate = false;
        match view {
            "front" => {
                self.yaw = -FRAC_PI_2;
                self.pitch = 0.0;
            }
            "top" => {
                self.yaw = -FRAC_PI_2;
                self.pitch = FRAC_PI_2;
            }
            "right" => {
                self.yaw = 0.0;
                self.pitch = 0.0;
            }
            "back" => {
                self.yaw = FRAC_PI_2;
                self.pitch = 0.0;
            }
            "left" => {
                self.yaw = PI;
                self.pitch = 0.0;
            }
            "bottom" => {
                self.yaw = -FRAC_PI_2;
                self.pitch = -FRAC_PI_2;
            }
            _ => {
                self.yaw = -FRAC_PI_4;
                // Equal inclination to all three world axes (true isometric).
                self.pitch = 1.0_f64.atan2(2.0_f64.sqrt());
            }
        }
        self.preserve_framing(framed);
        self.projected = None;
    }

    fn restore_named_camera(&mut self, camera: NamedCamera) {
        if !camera.valid() {
            return;
        }
        self.yaw = camera.yaw;
        self.pitch = camera.pitch;
        self.target = camera.target;
        self.span = camera.span;
        self.orthographic = camera.orthographic;
        // An explicit recall wins over deferred framing and continuous orbit.
        self.auto_rotate = false;
        self.first_fit = false;
        self.fit_requested = false;
        self.projected = None;
        self.hover.0 = None;
        self.empty_box_press = None;
        self.box_drag = None;
        self.pending_box_selection = None;
    }

    /// Toolbar for the parent panel: display toggles, view presets, print options.
    pub fn controls(&mut self, ui: &mut egui::Ui) {
        self.snap.controls(ui);
        egui::CollapsingHeader::new("精密計測（世界XYZ）")
            .show(ui, |ui| self.precision_measure.controls(ui));
        ui.horizontal_wrapped(|ui| {
            let before = ui_polish::nav_preset();
            let mut preset = before;
            ui.label("操作");
            egui::ComboBox::from_id_salt("nav-preset")
                .selected_text(preset.label())
                .show_ui(ui, |ui| {
                    for choice in ui_polish::NavPreset::ALL {
                        ui.selectable_value(&mut preset, choice, choice.label());
                    }
                });
            if preset != before {
                ui_polish::set_nav_preset(preset);
                // A failed save only means the choice is not remembered next time.
                let _ = ui_polish::save_nav_preset(preset);
            }
        });
        egui::CollapsingHeader::new("操作の割り当て")
            .default_open(false)
            .show(ui, |ui| {
                egui::Grid::new("nav-table").striped(true).show(ui, |ui| {
                    ui.label("");
                    ui.label("3D ビュー");
                    ui.label("キャンバス");
                    ui.end_row();
                    for (action, view, canvas) in ui_polish::nav_preset().table() {
                        ui.label(action);
                        ui.label(view);
                        ui.label(canvas);
                        ui.end_row();
                    }
                });
                ui.label("タッチ画面：二本指で拡大・縮小、二本指を同時に動かすと移動");
            });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.wireframe, "ワイヤー");
            ui.checkbox(&mut self.show_grid, "グリッド")
                .on_hover_text(format!(
                    "床の格子を表示します。通常はズームに応じた自動間隔、造形台は固定{} mm。キャンバスの格子吸着とは別の設定です。",
                    BED_GRID_MM
                ));
            ui.add_enabled(
                self.printer == Printer::Off,
                egui::Checkbox::new(&mut self.show_floor_axes, "床XY軸"),
            )
            .on_hover_text("通常グリッドの色付きXY軸だけを切り替えます。格子を非表示にすると軸も隠れます。");
            ui.checkbox(&mut self.show_orientation_axes, "XYZ方向軸")
                .on_hover_text("画面右下の方向表示だけを切り替えます。床の格子や形状には影響しません。");
            let mut orthographic = self.orthographic;
            if ui
                .checkbox(&mut orthographic, "正投影")
                .on_hover_text("外すと透視投影になります")
                .changed()
            {
                self.set_projection(orthographic);
            }
            ui.checkbox(&mut self.accurate_depth, "正確な奥行き")
                .on_hover_text("交差する面も前後を正しく描きます。ワイヤー表示中は従来の描画です");
            ui.checkbox(&mut self.show_orientation_cube, "視点キューブ")
                .on_hover_text("面をクリックすると正投影の向き、角で斜めの向きに切り替えます");
        });
        self.section.controls(ui, self.scene.bounds);
        ui.horizontal_wrapped(|ui| {
            for (label, view) in [
                ("上", "top"),
                ("前", "front"),
                ("横", "right"),
                ("下", "bottom"),
                ("後", "back"),
                ("左", "left"),
                ("斜め", "iso"),
            ] {
                if ui.small_button(label).clicked() {
                    self.set_view(view);
                }
            }
            if ui
                .small_button("全体")
                .on_hover_text("形を画面に収める · F")
                .clicked()
            {
                self.fit_requested = true;
            }
            ui.checkbox(&mut self.overhang_preview, "張り出し")
                .on_hover_text("この角度より下向きに急な面をオレンジで表示します");
            if self.overhang_preview {
                ui.add(
                    egui::DragValue::new(&mut self.overhang_limit_deg)
                        .range(0.0..=90.0)
                        .speed(0.5)
                        .suffix("°"),
                );
            }
        });
        egui::CollapsingHeader::new("名前付きビュー")
            .default_open(false)
            .show(ui, |ui| {
                let current = NamedCamera::capture(self);
                if let Some(camera) = self.named_views.show(ui, current) {
                    self.restore_named_camera(camera);
                    ui.ctx().request_repaint();
                }
            });
        ui.horizontal_wrapped(|ui| {
            ui.label("寸法線")
                .on_hover_text("表示中の形を囲む箱の大きさです。単位は mm です。");
            for (axis, shown) in ["X", "Y", "Z"].into_iter().zip(&mut self.dimension_axes) {
                ui.checkbox(shown, axis);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("ズーム速度");
            ui.add(
                egui::Slider::new(&mut self.zoom_speed, 0.25..=4.0)
                    .logarithmic(true)
                    .suffix("×"),
            )
            .on_hover_text("ホイールとピンチの倍率（このセッションのみ）");
            if ui.small_button("1×").clicked() {
                self.zoom_speed = 1.0;
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("造形台");
            egui::ComboBox::from_id_salt("print-bed")
                .selected_text(self.printer.name())
                .show_ui(ui, |ui| {
                    for printer in Printer::ALL {
                        ui.selectable_value(&mut self.printer, printer, printer.name());
                    }
                });
            if self.printer == Printer::Custom {
                for (axis, value) in ["X", "Y", "Z"].into_iter().zip(self.custom_bed.iter_mut()) {
                    ui.label(axis);
                    ui.add(
                        egui::DragValue::new(value)
                            .range(10.0..=1000.0)
                            .speed(1.0)
                            .suffix(" mm"),
                    );
                }
            }
        });
        self.lighting.controls(ui);
    }

    fn upload(&mut self, ctx: &egui::Context, image: egui::ColorImage) {
        let handle = match self.texture.take() {
            Some(mut texture) => {
                texture.set(image, egui::TextureOptions::LINEAR);
                texture
            }
            None => ctx.load_texture("viewport-depth", image, egui::TextureOptions::LINEAR),
        };
        self.texture = Some(handle);
    }

    /// Bounding box of the model: the mesh check's bounds, else the scene's bounds.
    fn model_box(&self) -> Option<(V3, V3)> {
        self.scene
            .report
            .as_ref()
            .and_then(|report| report.bounds)
            .map(|[min, max]| (min, max))
            .or_else(|| self.scene.bounds.map(|b| (b.min, b.max)))
    }

    fn bed_plan(&self) -> Option<BedPlan> {
        let volume = self.printer.volume(self.custom_bed)?;
        match self.model_box() {
            Some((min, max)) => {
                let size = print_info::size_of(min, max);
                let exceeding = print_info::exceeding_axes(size, volume);
                Some(BedPlan {
                    volume,
                    center: [(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5],
                    ground: min[2],
                    fits: !exceeding.iter().any(|over| *over),
                    exceeding,
                })
            }
            // No model: show an empty bed centred on the origin.
            None => Some(BedPlan {
                volume,
                center: [0.0, 0.0],
                ground: 0.0,
                fits: true,
                exceeding: [false; 3],
            }),
        }
    }

    /// Size, volume, weight, mesh state and the build-plate fit, top left.
    fn paint_print_info(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        dark: bool,
        ink: Color32,
        muted: Color32,
    ) {
        let Some(report) = self.scene.report.as_ref() else {
            return;
        };
        let Some([min, max]) = report.bounds else {
            return;
        };
        let size = print_info::size_of(min, max);
        let volume_cm3 = print_info::mm3_to_cm3(report.signed_volume_mm3.abs());
        let weight = print_info::pla_weight_g(volume_cm3);
        let warn = if dark {
            Color32::from_rgb(255, 98, 86)
        } else {
            Color32::from_rgb(200, 36, 28)
        };
        let visible = rect.intersect(painter.clip_rect());
        let footer = if self.scene.reduced || self.scene.invalid != 0 {
            40.0
        } else {
            24.0
        };
        let allowed = Rect::from_min_max(
            Pos2::new(visible.min.x, visible.min.y),
            Pos2::new(visible.max.x - 8.0, visible.max.y.min(rect.max.y - footer)),
        );
        let x = rect.min.x + 14.0;
        let mut y = rect.min.y + 30.0;
        if allowed.width() <= 0.0 || allowed.max.y - y < 11.0 {
            return;
        }
        let mut row = |variants: &[String], color| {
            let at = Pos2::new(x, y);
            for text in variants {
                let galley =
                    painter.layout_no_wrap(text.clone(), FontId::proportional(11.0), color);
                if !allowed.contains_rect(galley.mesh_bounds.translate(at.to_vec2())) {
                    continue;
                }
                painter.galley(at, galley, color);
                y += 16.0;
                break;
            }
        };
        let volume = |v: f64| {
            if v.abs() >= 1.0e6 || (v != 0.0 && v.abs() < 0.01) {
                format!("{v:.2e}")
            } else {
                format!("{v:.2}")
            }
        };
        let shown_volume = volume(volume_cm3);
        let (mass, mass_color) =
            if report.is_closed() && volume_cm3.is_finite() && weight.is_finite() {
                (
                    vec![
                        format!(
                            "メッシュの概算体積 {shown_volume} cm³ ・ PLA中実 約 {:.1} g",
                            weight
                        ),
                        format!("メッシュ概算 {shown_volume} cm³"),
                    ],
                    ink,
                )
            } else {
                (
                    vec![
                        "体積・重量は未判定（有効な閉じたメッシュが必要です）".into(),
                        "体積・重量は未判定".into(),
                    ],
                    warn,
                )
            };
        let bed = self.bed_plan();
        // An out-of-bed warning should survive restricted height and width
        // before informational rows. This only describes the preview mesh.
        if let Some(plan) = bed.as_ref().filter(|p| !p.fits) {
            let axes: Vec<&str> = ["X", "Y", "Z"]
                .into_iter()
                .zip(plan.exceeding)
                .filter(|(_, over)| *over)
                .map(|(axis, _)| axis)
                .collect();
            let axes = axes.join("・");
            row(
                &[
                    format!("表示メッシュは造形台の範囲外: {axes}"),
                    format!("表示メッシュは台外: {axes}"),
                    "表示メッシュは台外".into(),
                    "表示は台外".into(),
                ],
                warn,
            );
        }
        row(&mass, mass_color);
        if report.skipped_values > 0 {
            row(
                &[
                    format!("表示中に計測対象外が{}件", report.skipped_values),
                    "計測対象外あり".into(),
                ],
                muted,
            );
        }
        row(
            &[format!(
                "表示メッシュ寸法  X {:.1} × Y {:.1} × Z {:.1} mm",
                size[0], size[1], size[2]
            )],
            ink,
        );
        row(
            &[format!(
                "三角形 {} 枚  ・  {}",
                report.triangles,
                mesh_state(report)
            )],
            ink,
        );
        row(
            &[
                "印刷可否は未判定（重なり・自己交差・殻の内外・肉厚は未検査）".into(),
                "印刷可否は未判定".into(),
            ],
            muted,
        );
        if let Some(plan) = bed.filter(|p| p.fits) {
            let [w, d, h] = plan.volume;
            let name = format!("{} {:.0}×{:.0}×{:.0} mm", self.printer.name(), w, d, h);
            row(
                &[
                    format!("表示メッシュの外形寸法は造形台（{name}）内"),
                    "表示メッシュ寸法は台内".into(),
                ],
                muted,
            );
        }
        if self.overhang_preview {
            row(
                &[format!(
                    "張り出し: {:.0}° より下向きに急な面をオレンジで表示",
                    self.overhang_limit_deg
                )],
                muted,
            );
        }
    }

    fn basis(&self) -> (V3, V3, V3) {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        (
            [-sy, cy, 0.0],
            [-sp * cy, -sp * sy, cp],
            [cp * cy, cp * sy, sp],
        )
    }

    fn camera(&self, rect: Rect) -> Camera {
        let (right, up, eye) = self.basis();
        let span = self.span.max(MIN_CAMERA_SPAN);
        Camera {
            right,
            up,
            eye,
            target: self.target,
            scale: f64::from(rect.width().min(rect.height()).max(1.0)) / span,
            // Retain the normal inset, but never displace the focal point
            // outside a short viewport or consume the framing margin.
            center: rect.center() + Vec2::new(0.0, (rect.height() * 0.1).min(6.0)),
            perspective: !self.orthographic,
            // Twice the visible span: a moderate field of view.
            distance: span * PERSPECTIVE_DISTANCE_SPANS,
        }
    }

    /// The ordinary wheel zooms about the cursor. A modified vertical wheel
    /// event, unlike horizontal tilt or pinch, keeps the view center.
    fn wheel_zoom(input: &egui::InputState, options: egui::InputOptions) -> Option<(f64, bool)> {
        let modified_vertical = input
            .events
            .iter()
            .filter_map(|event| {
                let egui::Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                } = event
                else {
                    return None;
                };
                if !(modifiers.ctrl || modifiers.command) || !delta.y.is_finite() {
                    return None;
                }
                let scale = match unit {
                    egui::MouseWheelUnit::Point => 1.0,
                    egui::MouseWheelUnit::Line => options.line_scroll_speed,
                    egui::MouseWheelUnit::Page => input.viewport_rect().height(),
                };
                Some(f64::from(scale) * f64::from(delta.y))
            })
            .sum::<f64>();
        let exponent = modified_vertical * f64::from(options.scroll_zoom_speed);
        if exponent.is_finite() && exponent.abs() > 1.0e-6 {
            return Some((exponent.clamp(-1.25, 1.25).exp(), true));
        }

        let scroll = input.smooth_scroll_delta.y;
        (scroll.is_finite() && scroll.abs() > 0.01).then(|| {
            (
                (f64::from(scroll.clamp(-500.0, 500.0)) * 0.0025).exp(),
                false,
            )
        })
    }

    fn zoom_by(&mut self, rect: Rect, factor: f64, anchor: Option<Pos2>) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let factor = if self.zoom_speed == 1.0 {
            factor
        } else {
            (factor.ln() * self.zoom_speed).clamp(-700.0, 700.0).exp()
        };
        let span = (self.span / factor).clamp(MIN_CAMERA_SPAN, MAX_NAV_SPAN);
        if span == self.span {
            return;
        }
        let mut target = self.target;
        if let Some(p) = anchor {
            let before = self.camera(rect);
            let x = f64::from(p.x - before.center.x);
            let y = -f64::from(p.y - before.center.y);
            let units_per_point_change =
                (self.span - span) / f64::from(rect.width().min(rect.height()).max(1.0));
            target = add(
                target,
                add(
                    mul(before.right, x * units_per_point_change),
                    mul(before.up, y * units_per_point_change),
                ),
            );
        }
        // Commit scale and pivot together; an invalid cursor cannot corrupt either.
        if camera_navigation::valid_target(target) {
            self.span = span;
            self.target = target;
        }
    }

    /// Moves the target so the model follows a drag of `delta` screen points.
    fn pan_by_screen(&mut self, rect: Rect, delta: Vec2) {
        let camera = self.camera(rect);
        let target = add(
            self.target,
            add(
                mul(camera.right, -f64::from(delta.x) / camera.scale),
                mul(camera.up, f64::from(delta.y) / camera.scale),
            ),
        );
        if camera_navigation::valid_target(target) {
            self.target = target;
        }
    }

    fn fit_cached(&mut self) {
        let old_target = self.target.map(f64::to_bits);
        let old_span = self.span.to_bits();
        if let Some(bounds) = self.scene.bounds {
            self.target = bounds.center();
            let span = self.required_span(bounds);
            // Keep a readable fallback for a lone point or an end-on view,
            // but let a model with visible extent use the normal zoom range.
            self.span = if span > 0.0 {
                span.clamp(MIN_CAMERA_SPAN, MAX_NAV_SPAN)
            } else {
                ZERO_EXTENT_FIT_SPAN
            };
        } else {
            self.target = [0.0; 3];
            self.span = 140.0;
        }
        // A repeated Fit with an unchanged camera needs neither a new CPU
        // raster nor a texture upload. Scene/layout changes have their own key.
        if self.target.map(f64::to_bits) != old_target || self.span.to_bits() != old_span {
            self.projected = None;
        }
    }

    fn same_export_report_inputs(before: &[PreviewItem], after: &[PreviewItem]) -> bool {
        fn meshes(items: &[PreviewItem]) -> impl Iterator<Item = Option<&Arc<Mesh>>> {
            // Match persistence::mesh_stats_refs: only Mesh and B-rep
            // previews are exportable; every other value contributes one skip.
            items
                .iter()
                .flat_map(|i| i.tree.branches.values())
                .flatten()
                .map(|value| match value {
                    Value::Mesh(mesh) => Some(mesh),
                    Value::Brep(body) => Some(body.preview()),
                    _ => None,
                })
        }
        let (mut before, mut after) = (meshes(before), meshes(after));
        loop {
            match (before.next(), after.next()) {
                (None, None) => return true,
                (Some(None), Some(None)) => {}
                (Some(Some(a)), Some(Some(b))) if Arc::ptr_eq(a, b) => {}
                _ => return false,
            }
        }
    }

    fn audit_export_report(&mut self, items: &[PreviewItem]) -> Option<ExportReport> {
        #[cfg(test)]
        let start = PreviewPhases::mark();
        let report = persistence::mesh_stats_refs(items.iter().map(|item| &item.tree)).ok();
        #[cfg(test)]
        {
            PreviewPhases::record(start, |phase| &mut phase.stats_ms);
            self.cache_work.diagnostic_attempts += 1;
            self.cache_work.completed_diagnostics += usize::from(report.is_some());
        }
        report
    }

    fn ensure_scene(&mut self, items: &[PreviewItem]) {
        // Keep the previous immutable shared snapshot alive while comparing
        // report inputs. The render fingerprint only represents sampled values.
        let previous_items = self.last_items.take();
        let mut hasher = DefaultHasher::new();
        let mut selection_hasher = DefaultHasher::new();
        let mut hashed_values = 0usize;
        items.len().hash(&mut hasher);
        'fingerprint: for item in items.iter().take(MAX_VALUES) {
            item.node_id.hash(&mut hasher);
            item.node_id.hash(&mut selection_hasher);
            item.selected.hash(&mut selection_hasher);
            for (path, values) in &item.tree.branches {
                path.hash(&mut hasher);
                values.len().hash(&mut hasher);
                for value in values.iter().take(MAX_VALUES) {
                    hashed_values += 1;
                    if hashed_values > MAX_VALUES {
                        break 'fingerprint;
                    }
                    match value {
                        Value::Number(n) => {
                            0u8.hash(&mut hasher);
                            n.to_bits().hash(&mut hasher);
                        }
                        Value::Point(p) => {
                            1u8.hash(&mut hasher);
                            for v in p {
                                v.to_bits().hash(&mut hasher);
                            }
                        }
                        Value::Curve(c) => {
                            2u8.hash(&mut hasher);
                            (Arc::as_ptr(c) as usize).hash(&mut hasher);
                            c.points.len().hash(&mut hasher);
                            c.closed.hash(&mut hasher);
                        }
                        Value::Mesh(m) => {
                            3u8.hash(&mut hasher);
                            (Arc::as_ptr(m) as usize).hash(&mut hasher);
                            m.vertices.len().hash(&mut hasher);
                            m.triangles.len().hash(&mut hasher);
                        }
                        Value::Surface(s) => {
                            4u8.hash(&mut hasher);
                            (Arc::as_ptr(s.preview()) as usize).hash(&mut hasher);
                        }
                        Value::Solid(s) => {
                            5u8.hash(&mut hasher);
                            (Arc::as_ptr(s.preview()) as usize).hash(&mut hasher);
                        }
                        Value::Brep(b) => {
                            6u8.hash(&mut hasher);
                            (Arc::as_ptr(b.preview()) as usize).hash(&mut hasher);
                        }
                        Value::Cage(c) => {
                            7u8.hash(&mut hasher);
                            (Arc::as_ptr(c.preview()) as usize).hash(&mut hasher);
                        }
                        Value::Gcode(j) => {
                            8u8.hash(&mut hasher);
                            (Arc::as_ptr(j) as usize).hash(&mut hasher);
                        }
                        Value::Plane(plane) => {
                            9u8.hash(&mut hasher);
                            for v in plane
                                .origin
                                .iter()
                                .chain(&plane.x_axis)
                                .chain(&plane.y_axis)
                            {
                                v.to_bits().hash(&mut hasher);
                            }
                        }
                        Value::Path(p) => {
                            10u8.hash(&mut hasher);
                            p.hash(&mut hasher);
                        }
                        Value::Null => 11u8.hash(&mut hasher),
                        Value::Text(t) => {
                            12u8.hash(&mut hasher);
                            t.hash(&mut hasher);
                        }
                    }
                }
            }
        }
        let hash = hasher.finish();
        let selection_hash = selection_hasher.finish();
        if self.geometry_hash == Some(hash) {
            // Full-model bounds and print diagnostics include unrendered values.
            // If the render hash stopped at its cap, compare report inputs on
            // a new shared snapshot without rebuilding the sampled scene.
            if (hashed_values >= MAX_VALUES || items.len() > MAX_VALUES)
                && previous_items
                    .as_ref()
                    .is_none_or(|old| !Self::same_export_report_inputs(old.as_slice(), items))
            {
                let previous_bed = self.bed_plan();
                self.scene.report = self.audit_export_report(items);
                if self.bed_plan() != previous_bed {
                    self.projected = None;
                }
            }
            if self.selection_hash != Some(selection_hash) {
                let selected: std::collections::HashSet<_> = items
                    .iter()
                    .filter(|item| item.selected)
                    .map(|item| item.node_id)
                    .collect();
                for triangle in &mut self.scene.triangles {
                    triangle.selected = selected.contains(&triangle.node_id);
                }
                for segment in &mut self.scene.segments {
                    segment.selected = selected.contains(&segment.node_id);
                }
                for point in &mut self.scene.points {
                    point.selected = selected.contains(&point.node_id);
                }
                self.selection_hash = Some(selection_hash);
                self.generation = self.generation.wrapping_add(1);
                self.projected = None;
            }
            return;
        }

        #[cfg(test)]
        {
            self.cache_work.scene_builds += 1;
        }
        let mut scene = Scene::default();
        let mut value_count = 0;
        'items: for item in items {
            for values in item.tree.branches.values() {
                for value in values {
                    value_count += 1;
                    if value_count > MAX_VALUES {
                        scene.reduced = true;
                        break 'items;
                    }
                    match value {
                        Value::Number(_) | Value::Plane(_) => {}
                        Value::Point(p) => {
                            if !valid(*p) {
                                scene.invalid += 1;
                                continue;
                            }
                            scene.include(*p);
                            // Bounded by MAX_VALUES; thinned evenly once the scene is complete.
                            scene.points.push(WorldPoint {
                                p: *p,
                                node_id: item.node_id,
                                selected: item.selected,
                            });
                        }
                        Value::Curve(curve) => {
                            add_curve(&mut scene, curve, item.node_id, item.selected);
                            scene.curve_sources.push(Arc::clone(curve));
                        }
                        Value::Mesh(mesh) => {
                            add_mesh(&mut scene, mesh, item.node_id, item.selected);
                            scene.mesh_sources.push(Arc::clone(mesh));
                        }
                        Value::Surface(s) => {
                            add_mesh(&mut scene, s.preview(), item.node_id, item.selected);
                            scene.mesh_sources.push(Arc::clone(s.preview()));
                        }
                        Value::Solid(s) => {
                            add_mesh(&mut scene, s.preview(), item.node_id, item.selected);
                            scene.mesh_sources.push(Arc::clone(s.preview()));
                        }
                        Value::Brep(b) => {
                            add_mesh(&mut scene, b.preview(), item.node_id, item.selected);
                            scene.mesh_sources.push(Arc::clone(b.preview()));
                        }
                        Value::Cage(c) => {
                            add_mesh(&mut scene, c.preview(), item.node_id, item.selected);
                            scene.mesh_sources.push(Arc::clone(c.preview()));
                        }
                        Value::Gcode(job) => {
                            add_gcode(&mut scene, job, item.node_id, item.selected);
                        }
                        // Text has no shape to draw; it is shown in the value view.
                        Value::Path(_) | Value::Null | Value::Text(_) => {}
                    }
                }
            }
        }
        if scene.points.len() > MAX_POINTS {
            // Keep a spread across the whole list instead of only its first entries.
            scene.points = thin_evenly(std::mem::take(&mut scene.points), MAX_POINTS);
            scene.reduced = true;
        }
        scene.report = self.audit_export_report(items);
        scene.rebuild_triangle_blocks();
        self.scene = scene;
        self.geometry_hash = Some(hash);
        self.selection_hash = Some(selection_hash);
        self.generation = self.generation.wrapping_add(1);
        self.projected = None;
    }

    fn refresh_section(&mut self) {
        let plane = self.section.plane();
        let previous = self.section_scene.as_ref().map(|(_, plane, _)| *plane);
        self.precision_measure.update_section(previous, plane);
        match plane {
            Some(plane) => {
                if self
                    .section_scene
                    .as_ref()
                    .is_some_and(|(generation, cached, _)| {
                        *generation == self.generation && *cached == plane
                    })
                {
                    return;
                }
                let clipped = section_display::clipped_scene(&self.scene, plane);
                self.section_scene = Some((self.generation, plane, clipped));
            }
            None => {
                if self.section_scene.take().is_none() {
                    return;
                }
            }
        }
        // A press made on an older section must never complete against a new one.
        self.projected = None;
        self.empty_box_press = None;
        self.pending_box_selection = None;
        if let Some(drag) = &mut self.box_drag {
            drag.cancelled = true;
        }
    }

    fn display_scene(&self) -> &Scene {
        self.section_scene
            .as_ref()
            .filter(|(generation, plane, _)| {
                *generation == self.generation && Some(*plane) == self.section.plane()
            })
            .map_or(&self.scene, |(_, _, scene)| scene)
    }

    fn projection_hash(&self, rect: Rect, dark: bool, scale: f32) -> u64 {
        let mut h = DefaultHasher::new();
        self.generation.hash(&mut h);
        let section = self.section.plane();
        section.is_some().hash(&mut h);
        if let Some(plane) = section {
            plane.hash_into(&mut h);
        }
        self.yaw.to_bits().hash(&mut h);
        self.pitch.to_bits().hash(&mut h);
        self.span.to_bits().hash(&mut h);
        for v in self.target {
            v.to_bits().hash(&mut h);
        }
        for v in [rect.min.x, rect.min.y, rect.max.x, rect.max.y] {
            v.to_bits().hash(&mut h);
        }
        self.wireframe.hash(&mut h);
        self.show_grid.hash(&mut h);
        if self.show_grid && self.printer == Printer::Off {
            self.show_floor_axes.hash(&mut h);
        }
        dark.hash(&mut h);
        self.orthographic.hash(&mut h);
        self.printer.hash(&mut h);
        for v in self.custom_bed {
            v.to_bits().hash(&mut h);
        }
        self.overhang_preview.hash(&mut h);
        self.overhang_limit_deg.to_bits().hash(&mut h);
        self.accurate_depth.hash(&mut h);
        self.lighting.revision.hash(&mut h);
        scale.to_bits().hash(&mut h);
        h.finish()
    }

    fn project(&self, camera: Camera, rect: Rect, scale: f32, dark: bool, hash: u64) -> Projection {
        self.project_with_lod(camera, rect, scale, dark, hash, true)
    }

    fn project_with_lod(
        &self,
        camera: Camera,
        rect: Rect,
        scale: f32,
        dark: bool,
        hash: u64,
        allow_lod: bool,
    ) -> Projection {
        let scene = self.display_scene();
        let mut under = Vec::new();
        let mut over = Vec::new();
        let bed = self.bed_plan();
        let ground = bed.map_or_else(
            || self.scene.bounds.map_or(0.0, |b| b.min[2].min(0.0)),
            |plan| plan.ground,
        );
        match bed {
            Some(plan) => paint_bed(&mut under, &mut over, camera, plan, self.show_grid, dark),
            None if self.show_grid => paint_grid(
                &mut under,
                camera,
                self.span,
                ground,
                dark,
                self.show_floor_axes,
            ),
            None => {}
        }
        if let Some(bounds) = scene.bounds {
            paint_shadow(&mut under, camera, bounds, ground, dark);
        }

        // Depth-correct path: one z-buffer texture. Wireframe keeps the painter.
        let raster_on = self.accurate_depth && !self.wireframe;
        let overhang_on = self.overhang_preview;
        let limit = self.overhang_limit_deg;

        let light = normalize(add(
            add(mul(camera.eye, 0.6), mul(camera.up, 0.9)),
            mul(camera.right, -0.65),
        ));
        let specular_direction = normalize(add(light, camera.eye));
        // Settings are validated transactionally; keep the original light for
        // the default, unsupported area lights, or an invalid internal camera.
        let lighting = self
            .lighting
            .settings
            .compile(light, camera.eye)
            .ok()
            .flatten();
        let lod = allow_lod && raster_on && scene.triangles.len() > LOD_MIN_TRIANGLES;
        let mut projected: Vec<_> = scene
            .triangles
            .chunks(TRIANGLE_BLOCK_SIZE)
            .enumerate()
            .filter(|(block, chunk)| {
                chunk.len() < 16
                    || scene
                        .triangle_blocks
                        .get(*block)
                        .is_none_or(|bounds| !bounds.offscreen(camera, rect))
            })
            .flat_map(|(block, chunk)| {
                chunk
                    .iter()
                    .enumerate()
                    .map(move |(offset, triangle)| (block * TRIANGLE_BLOCK_SIZE + offset, triangle))
            })
            .filter_map(|(_, triangle)| {
                let p = triangle.p.map(|v| camera.project(v));
                if p.iter().any(|v| !v.x.is_finite() || !v.y.is_finite()) {
                    return None;
                }
                let bbox = Rect::from_points(&p);
                if !bbox.intersects(rect) {
                    return None;
                }
                // Only the fallback painter needs a mean depth for sorting.
                let depth = if raster_on {
                    0.0
                } else {
                    triangle.p.iter().map(|v| camera.depth(*v)).sum::<f64>() / 3.0
                };
                Some((triangle, p, depth))
            })
            .collect();
        if !raster_on {
            projected.sort_unstable_by(|a, b| a.2.total_cmp(&b.2));
        }

        // An empty depth pass would produce only transparent pixels and
        // background owners. Keep its logical dimensions, but skip allocation,
        // clearing and uploading the texture until there is a visible face.
        let raster_size = if raster_on {
            raster_dimensions(rect, scale)
        } else {
            [0, 0]
        };
        #[cfg(test)]
        let start = PreviewPhases::mark();
        let mut frame = (raster_on && !projected.is_empty())
            .then(|| Frame::with_picking(raster_size[0], raster_size[1]));
        #[cfg(test)]
        let mut raster_time = start.map(|start| start.elapsed());
        let mut surface = egui::Mesh::default();
        if !raster_on {
            surface.vertices.reserve(projected.len() * 3);
            surface.indices.reserve(projected.len() * 3);
        }
        let mut triangles = Vec::new();
        let mut raster_nodes = Vec::new();
        if raster_on {
            raster_nodes.reserve(projected.len());
        } else {
            triangles.reserve(projected.len());
        }
        let mut wires = Vec::new();
        let reduced_shading = self.frame_budget.reduced();
        for (triangle, p, _) in projected {
            // Camera distance/zoom enter through projection, and DPI through the
            // actual rounded texture size. Use the SAME vertices for the coverage
            // preflight and the raster so the decision cannot lose a pick sample.
            let raster_vertices = raster_on.then(|| {
                std::array::from_fn(|i| {
                    let pos = raster_position(rect, raster_size, p[i]);
                    RasterVertex {
                        x: pos.x,
                        y: pos.y,
                        key: camera.key(triangle.p[i]) as f32,
                        rgb: [0.0; 3],
                    }
                })
            });
            if lod
                && raster_vertices
                    .as_ref()
                    .is_some_and(|v| !raster_triangle_may_cover_sample(*v, raster_size))
            {
                continue;
            }
            let kind = if overhang_on
                && !triangle.plate
                && print_info::is_overhang_face(triangle.face, limit)
            {
                SurfaceKind::Overhang
            } else if triangle.selected {
                SurfaceKind::Selected
            } else {
                SurfaceKind::Normal
            };
            let shade = |mut normal: V3, at: V3| -> Color32 {
                if dot(normal, camera.eye) < 0.0 {
                    normal = mul(normal, -1.0);
                }
                if !self.wireframe
                    && matches!(kind, SurfaceKind::Normal)
                    && let Some(lighting) = &lighting
                {
                    let brightness = lighting.brightness(normal, at);
                    let base = surface_color(kind, dark, 1.0, false);
                    let rgb = [base.r(), base.g(), base.b()];
                    let rgb: [u8; 3] = std::array::from_fn(|j| {
                        (f64::from(rgb[j]) * brightness[j]).clamp(0.0, 255.0) as u8
                    });
                    return Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                }
                let diffuse = dot(normal, light).max(0.0);
                let facing = dot(normal, camera.eye).abs().clamp(0.0, 1.0);
                let soft_specular = if reduced_shading {
                    0.0
                } else {
                    dot(normal, specular_direction).max(0.0).powf(28.0) * 0.12
                };
                let brightness = (0.42 + diffuse * 0.62 + soft_specular + (1.0 - facing) * 0.08)
                    .clamp(0.28, 1.15);
                surface_color(kind, dark, brightness, self.wireframe)
            };
            // Reduced shading still submits every retained triangle at exactly
            // the same screen positions, depth keys and source ownership.
            let colors = if reduced_shading {
                // One sample at the centroid keeps viewport lighting consistent.
                let [a, b, c] = triangle.p;
                [shade(triangle.face, mul(add(add(a, b), c), 1.0 / 3.0)); 3]
            } else {
                std::array::from_fn(|i| shade(triangle.normals[i], triangle.p[i]))
            };
            match (frame.as_mut(), raster_vertices) {
                (Some(frame), Some(mut vertices)) => {
                    for (vertex, color) in vertices.iter_mut().zip(colors) {
                        vertex.rgb = [
                            f32::from(color.r()),
                            f32::from(color.g()),
                            f32::from(color.b()),
                        ];
                    }
                    raster_nodes.push(triangle.node_id);
                    // Bounded by MAX_TRIANGLES; zero is reserved for background.
                    #[cfg(test)]
                    let start = raster_time.map(|_| std::time::Instant::now());
                    frame.triangle_with_owner(vertices, raster_nodes.len() as u32);
                    #[cfg(test)]
                    if let (Some(start), Some(elapsed)) = (start, &mut raster_time) {
                        *elapsed += start.elapsed();
                    }
                }
                _ => {
                    let base = surface.vertices.len() as u32;
                    for (i, pos) in p.iter().enumerate() {
                        surface.vertices.push(egui::epaint::Vertex {
                            pos: *pos,
                            uv: egui::epaint::WHITE_UV,
                            color: colors[i],
                        });
                    }
                    surface
                        .indices
                        .extend_from_slice(&[base, base + 1, base + 2]);
                }
            }
            if !raster_on {
                triangles.push(PickTriangle {
                    p,
                    node_id: triangle.node_id,
                });
            }
            if self.wireframe && wires.len() < 24_000 {
                let color = if triangle.selected {
                    Color32::from_rgba_unmultiplied(36, 137, 117, 115)
                } else if dark {
                    Color32::from_rgba_unmultiplied(175, 199, 211, 85)
                } else {
                    Color32::from_rgba_unmultiplied(73, 101, 115, 85)
                };
                for edge in [[p[0], p[1]], [p[1], p[2]], [p[2], p[0]]] {
                    wires.push(Shape::line_segment(edge, Stroke::new(0.65_f32, color)));
                }
            }
        }
        let mut raster_owners = Vec::new();
        #[cfg(test)]
        let start = PreviewPhases::mark();
        let image = frame.map(|frame| {
            let [width, height] = frame.size();
            let (rgba, owners) = frame.into_rgba_and_owners();
            raster_owners = owners.unwrap_or_default();
            egui::ColorImage::from_rgba_unmultiplied([width, height], &rgba)
        });
        #[cfg(test)]
        {
            PreviewPhases::record(start, |phase| &mut phase.conversion_ms);
            if let Some(raster_time) = raster_time {
                PreviewPhases::add(raster_time, |phase| &mut phase.raster_ms);
            }
            if PREVIEW_DIGEST.get().is_some() {
                let mut h = DefaultHasher::new();
                if let Some(image) = &image {
                    image.size.hash(&mut h);
                    for pixel in &image.pixels {
                        pixel.to_array().hash(&mut h);
                    }
                }
                raster_owners.hash(&mut h);
                raster_nodes.hash(&mut h);
                PREVIEW_DIGEST.set(Some(h.finish()));
            }
        }
        if !raster_on && !surface.vertices.is_empty() {
            under.push(Shape::mesh(surface));
        }
        over.extend(wires);

        let mut segments = Vec::with_capacity(scene.segments.len());
        for segment in &scene.segments {
            let a = camera.project(segment.a);
            let b = camera.project(segment.b);
            if !Rect::from_two_pos(a, b).expand(3.0).intersects(rect) {
                continue;
            }
            let color = if let (Some(c), false) = (segment.color, segment.selected) {
                Color32::from_rgb(c[0], c[1], c[2])
            } else if segment.selected {
                Color32::from_rgb(29, 156, 126)
            } else if dark {
                Color32::from_rgb(184, 211, 222)
            } else {
                Color32::from_rgb(69, 105, 123)
            };
            over.push(Shape::line_segment(
                [a, b],
                Stroke::new(if segment.selected { 2.2 } else { 1.65_f32 }, color),
            ));
            segments.push(PickSegment {
                a,
                b,
                node_id: segment.node_id,
            });
        }
        let mut points = Vec::with_capacity(scene.points.len());
        for point in &scene.points {
            let p = camera.project(point.p);
            if !rect.expand(5.0).contains(p) {
                continue;
            }
            let color = if point.selected {
                Color32::from_rgb(28, 158, 125)
            } else if dark {
                Color32::from_rgb(194, 211, 223)
            } else {
                Color32::from_rgb(61, 94, 115)
            };
            over.push(Shape::circle_filled(
                p,
                if point.selected { 4.2 } else { 3.0 },
                color,
            ));
            over.push(Shape::circle_stroke(
                p,
                if point.selected { 4.2 } else { 3.0 },
                Stroke::new(
                    1.0_f32,
                    if dark {
                        Color32::from_rgb(31, 49, 57)
                    } else {
                        Color32::WHITE
                    },
                ),
            ));
            points.push(PickPoint {
                p,
                node_id: point.node_id,
            });
        }
        Projection {
            hash,
            reduced_shading,
            raster: raster_on,
            rect,
            raster_size,
            image,
            under,
            over,
            raster_owners,
            raster_nodes,
            triangles: Arc::new(triangles),
            segments: Arc::new(segments),
            points: Arc::new(points),
            pick_indices: Arc::new(OnceLock::new()),
            last_pick: Cell::new(None),
        }
    }

    fn pick(&self, point: Pos2) -> Option<u64> {
        self.element_at(point).map(|(node_id, _)| node_id)
    }

    fn request_pick_index(&self) {
        if let Some(projection) = self.projected.as_ref() {
            pick_index::request(
                &self.pick_build_busy,
                &projection.pick_indices,
                projection.rect,
                &projection.points,
                &projection.segments,
                &projection.triangles,
            );
        }
    }

    /// The node and the kind of element (point, edge or surface) under `point`.
    fn element_at(&self, point: Pos2) -> Option<(u64, ElementKind)> {
        let projection = self.projected.as_ref()?;
        if !projection.rect.contains(point) {
            return None;
        }
        self.request_pick_index();
        if let Some((at, result)) = projection.last_pick.get()
            && at == point
        {
            return result;
        }
        let result = Self::element_at_projection(projection, point);
        projection.last_pick.set(Some((point, result)));
        result
    }

    fn element_at_projection(projection: &Projection, point: Pos2) -> PickResult {
        let indices = projection.pick_indices.get();
        // Points and curves are deliberately drawn on top of solid surfaces.
        // Both paths keep the exact predicates and reverse paint priority.
        let point_hit = indices.map_or_else(
            || {
                projection
                    .points
                    .iter()
                    .rposition(|p| p.p.distance(point) < 8.0)
            },
            |index| index.point(point, &projection.points),
        );
        if let Some(i) = point_hit {
            return Some((projection.points[i].node_id, ElementKind::Point));
        }
        let segment_hit = indices.map_or_else(
            || {
                projection
                    .segments
                    .iter()
                    .rposition(|s| segment_distance(point, s.a, s.b) < 6.0)
            },
            |index| index.segment(point, &projection.segments),
        );
        if let Some(i) = segment_hit {
            return Some((projection.segments[i].node_id, ElementKind::Curve));
        }
        if !projection.raster {
            // The fallback painter sorts surfaces back-to-front. The last
            // covering triangle is the topmost layer, even in wireframe mode.
            let triangle_hit = indices.map_or_else(
                || {
                    projection
                        .triangles
                        .iter()
                        .rposition(|t| in_triangle(point, t.p))
                },
                |index| index.triangle(point, &projection.triangles),
            );
            return triangle_hit.map(|i| (projection.triangles[i].node_id, ElementKind::Face));
        }

        // Use the centre of the actual texture pixel under the pointer. This
        // accounts for high DPI, raster budget scaling and dimension rounding.
        let pos = raster_position(projection.rect, projection.raster_size, point);
        if pos.x < 0.0
            || pos.y < 0.0
            || pos.x >= projection.raster_size[0] as f32
            || pos.y >= projection.raster_size[1] as f32
        {
            return None;
        }
        // Reuse the exact winning triangle from the already-rendered pixel.
        // No triangle walk, barycentric recomputation or ambiguous depth tie.
        let index = pos.y.floor() as usize * projection.raster_size[0] + pos.x.floor() as usize;
        let owner = *projection.raster_owners.get(index)?;
        projection
            .raster_nodes
            .get(owner.checked_sub(1)? as usize)
            .copied()
            .map(|node_id| (node_id, ElementKind::Face))
    }

    fn paint_axes(&self, painter: &egui::Painter, rect: Rect, camera: Camera, dark: bool) {
        let Some(overlay) = axis_overlay_layout(rect, camera) else {
            return;
        };
        let (backing, colors) = axis_overlay_palette(dark);
        let origin = overlay.origin;
        painter.circle_filled(origin, AXIS_OVERLAY_RADIUS, backing);

        // Dotted leaders are annotations, not projected world axes. Keep the
        // actual rays at their original projected endpoints.
        for (mark, color) in overlay.marks.iter().zip(colors) {
            for fraction in [0.25, 0.5, 0.75] {
                let p = mark.end + (mark.label - mark.end) * fraction;
                painter.circle_filled(p, 0.9, color);
            }
        }
        let mut order = [0, 1, 2];
        order.sort_by(|&a, &b| overlay.marks[a].depth.total_cmp(&overlay.marks[b].depth));
        for index in order {
            let mark = &overlay.marks[index];
            let color = colors[index];
            if !mark.end_on {
                painter.line_segment([origin, mark.end], Stroke::new(2.2_f32, color));
                painter.circle_filled(mark.end, 2.8, color);
            }
        }
        painter.circle_filled(
            origin,
            2.0,
            if dark {
                Color32::from_gray(220)
            } else {
                Color32::from_gray(72)
            },
        );
        // A nearly end-on axis has no meaningful screen direction. A ring
        // with a dot (towards the eye) or cross (away) avoids inventing a ray.
        for (mark, color) in overlay.marks.iter().zip(colors) {
            if mark.end_on {
                painter.circle_filled(mark.end, 5.0, backing);
                painter.circle_stroke(mark.end, 4.4, Stroke::new(1.2_f32, color));
                if mark.depth >= 0.0 {
                    painter.circle_filled(mark.end, 1.7, color);
                } else {
                    for diagonal in [Vec2::new(1.7, 1.7), Vec2::new(1.7, -1.7)] {
                        painter.line_segment(
                            [mark.end - diagonal, mark.end + diagonal],
                            Stroke::new(1.0_f32, color),
                        );
                    }
                }
            }
        }
        // Text is the last layer, with an opaque local backing even where
        // an annotation passes nearby. XYZ are distinguishable without color.
        for ((mark, color), label) in overlay.marks.iter().zip(colors).zip(["X", "Y", "Z"]) {
            painter.rect_filled(axis_label_rect(mark.label), 2.0, backing);
            painter.text(
                mark.label,
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(11.0),
                color,
            );
        }
    }
}

// All dimensions are egui logical points; no physical pixel assumptions.
const AXIS_OVERLAY_RADIUS: f32 = 46.0;
const AXIS_RAY_LENGTH: f32 = 22.0;
const AXIS_LABEL_RADIUS: f32 = 35.0;
const AXIS_LABEL_SIZE: f32 = 14.0;
const AXIS_LABEL_SEPARATION: f32 = 22.0;

struct AxisOverlayMark {
    end: Pos2,
    label: Pos2,
    depth: f64,
    end_on: bool,
}

struct AxisOverlayLayout {
    origin: Pos2,
    marks: [AxisOverlayMark; 3],
}

fn axis_label_rect(center: Pos2) -> Rect {
    Rect::from_center_size(center, Vec2::splat(AXIS_LABEL_SIZE))
}

/// The opaque backing isolates this local palette from arbitrary scene colors.
fn axis_overlay_palette(dark: bool) -> (Color32, [Color32; 3]) {
    if dark {
        (
            Color32::from_rgb(25, 40, 48),
            [
                Color32::from_rgb(255, 143, 136),
                Color32::from_rgb(135, 222, 170),
                Color32::from_rgb(150, 194, 255),
            ],
        )
    } else {
        (
            Color32::from_rgb(250, 253, 253),
            [
                Color32::from_rgb(157, 45, 43),
                Color32::from_rgb(22, 112, 66),
                Color32::from_rgb(32, 85, 160),
            ],
        )
    }
}

fn axis_overlay_layout(rect: Rect, camera: Camera) -> Option<AxisOverlayLayout> {
    // Preserve the existing small-viewport suppression and bottom-right anchor.
    let width = rect.width();
    let height = rect.height();
    if !width.is_finite() || !height.is_finite() || width < 250.0 || height < 160.0 {
        return None;
    }
    let origin = Pos2::new(rect.max.x - 48.0, rect.max.y - 65.0);
    if !origin.x.is_finite()
        || !origin.y.is_finite()
        || camera
            .right
            .iter()
            .chain(&camera.up)
            .chain(&camera.eye)
            .any(|component| !component.is_finite())
    {
        return None;
    }
    // Same orientation and screen-Y sign as Camera::project, but independent
    // of target, zoom and perspective foreshortening of world positions.
    let mut marks: [AxisOverlayMark; 3] = std::array::from_fn(|axis| {
        let delta = Vec2::new(camera.right[axis] as f32, -camera.up[axis] as f32);
        let end = origin + delta * AXIS_RAY_LENGTH;
        AxisOverlayMark {
            end,
            label: origin,
            depth: camera.eye[axis],
            end_on: delta.length() < 0.10,
        }
    });
    // Give the most visible rays first choice; tie order is stable XYZ.
    let mut order = [0, 1, 2];
    order.sort_by(|&a, &b| {
        marks[b]
            .end
            .distance(origin)
            .total_cmp(&marks[a].end.distance(origin))
    });
    let mut placed: [Option<Pos2>; 3] = [None; 3];
    for index in order {
        let mark = &marks[index];
        let delta = mark.end - origin;
        let desired = origin
            + if mark.end_on {
                Vec2::new(0.0, AXIS_LABEL_RADIUS)
            } else {
                delta.normalized() * AXIS_LABEL_RADIUS
            };
        let fits = |p: Pos2| {
            placed
                .iter()
                .flatten()
                .all(|other| p.distance(*other) >= AXIS_LABEL_SEPARATION)
        };
        let label = if fits(desired) {
            desired
        } else {
            // Eight equally spaced fallback slots. At this radius a label can
            // exclude at most two neighboring slots; two placed labels cannot
            // exhaust the ring. Prefer the nearest free slot.
            (0..8)
                .map(|i| {
                    let angle = i as f32 * std::f32::consts::FRAC_PI_4;
                    origin + Vec2::new(angle.cos(), angle.sin()) * AXIS_LABEL_RADIUS
                })
                .filter(|&p| fits(p))
                .min_by(|a, b| a.distance(desired).total_cmp(&b.distance(desired)))?
        };
        marks[index].label = label;
        placed[index] = Some(label);
    }
    Some(AxisOverlayLayout { origin, marks })
}

/// Coloured toolpath lines of a G-code job (colours follow the パスプレビュー node).
fn add_gcode(scene: &mut Scene, job: &nodes::gcode_job::GcodeJob, node_id: u64, selected: bool) {
    let remaining = MAX_SEGMENTS.saturating_sub(scene.segments.len());
    if remaining == 0 {
        scene.reduced = true;
        return;
    }
    for (a, b, color) in job.preview_segments(remaining) {
        if !valid(a) || !valid(b) {
            scene.invalid += 1;
            continue;
        }
        scene.include(a);
        scene.include(b);
        scene.segments.push(WorldSegment {
            a,
            b,
            node_id,
            selected,
            color: Some(color),
        });
    }
}

fn add_curve(scene: &mut Scene, curve: &Curve, node_id: u64, selected: bool) {
    let remaining = MAX_SEGMENTS.saturating_sub(scene.segments.len());
    if remaining == 0 {
        scene.reduced = true;
        return;
    }
    let n = curve.points.len();
    if n == 0 {
        return;
    }
    let stride = n.div_ceil(remaining.max(1)).max(1);
    if stride > 1 {
        scene.reduced = true;
    }
    let mut previous = None;
    let mut first = None;
    for i in (0..n).step_by(stride).chain(std::iter::once(n - 1)) {
        let p = curve.points[i];
        if !valid(p) {
            scene.invalid += 1;
            previous = None;
            continue;
        }
        scene.include(p);
        if first.is_none() {
            first = Some(p);
        }
        if let Some(a) = previous
            && a != p
            && scene.segments.len() < MAX_SEGMENTS
        {
            scene.segments.push(WorldSegment {
                a,
                b: p,
                node_id,
                selected,
                color: None,
            });
        }
        previous = Some(p);
    }
    if curve.closed
        && let (Some(a), Some(b)) = (previous, first)
        && a != b
        && scene.segments.len() < MAX_SEGMENTS
    {
        scene.segments.push(WorldSegment {
            a,
            b,
            node_id,
            selected,
            color: None,
        });
    }
    if n == 1 && valid(curve.points[0]) {
        scene.points.push(WorldPoint {
            p: curve.points[0],
            node_id,
            selected,
        });
    }
}

/// Maximum faces per vertex that contribute to a smoothed normal.
const MAX_FACES_PER_VERTEX: u32 = 48;

fn add_mesh(scene: &mut Scene, mesh: &Mesh, node_id: u64, selected: bool) {
    scene.total_triangles = scene.total_triangles.saturating_add(mesh.triangles.len());
    let remaining = MAX_TRIANGLES.saturating_sub(scene.triangles.len());
    if remaining == 0 {
        scene.reduced = true;
        return;
    }
    for index in nodes::mesh_gpu::preview::sample_indices(mesh.vertices.len(), MAX_BOUND_SAMPLES) {
        scene.include(mesh.vertices[index]);
    }
    if mesh.triangles.len() > remaining {
        scene.reduced = true;
    }

    // Per-vertex adjacency (capped, in insertion order) lets smooth faces share
    // normals while hard creases stay. It is stored as a flat CSR table so no
    // per-vertex allocation or hashing is needed; the summation order matches the
    // original `HashMap<u32, Vec<usize>>` exactly, so the normals are bit-identical.
    // Face storage grows with the faces that survive validation; nothing is
    // reserved for the sampled budget, which may be mostly rejected.
    let mut normals: Vec<(V3, [u32; 3], [V3; 3])> = Vec::new();
    for index in nodes::mesh_gpu::preview::sample_indices(mesh.triangles.len(), remaining) {
        let indices = &mesh.triangles[index];
        let Some(&a) = mesh.vertices.get(indices[0] as usize) else {
            scene.invalid += 1;
            continue;
        };
        let Some(&b) = mesh.vertices.get(indices[1] as usize) else {
            scene.invalid += 1;
            continue;
        };
        let Some(&c) = mesh.vertices.get(indices[2] as usize) else {
            scene.invalid += 1;
            continue;
        };
        if !valid(a) || !valid(b) || !valid(c) {
            scene.invalid += 1;
            continue;
        }
        scene.include(a);
        scene.include(b);
        scene.include(c);
        let normal = cross(sub(b, a), sub(c, a));
        let length = dot(normal, normal).sqrt();
        if !length.is_finite() || length < 1.0e-24 {
            scene.invalid += 1;
            continue;
        }
        normals.push((mul(normal, 1.0 / length), *indices, [a, b, c]));
    }
    if normals.is_empty() {
        return;
    }
    // The adjacency table is indexed by vertex id when the vertex buffer is
    // comparable to the surviving faces. A sparse buffer (e.g. a large welded
    // preview of which few vertices are sampled) is first compacted to the
    // referenced ids so the scratch stays proportional to the faces. Ids are only
    // used as table keys, so this cannot change any normal.
    let slots = if mesh.vertices.len() <= normals.len().saturating_mul(12).max(4096) {
        mesh.vertices.len()
    } else {
        let mut ids: Vec<u32> = normals.iter().flat_map(|n| n.1).collect();
        ids.sort_unstable();
        ids.dedup();
        for entry in &mut normals {
            for id in &mut entry.1 {
                *id = ids.binary_search(id).unwrap_or(0) as u32;
            }
        }
        ids.len()
    };
    let mut offsets = vec![0u32; slots + 1];
    for (_, indices, _) in &normals {
        for vertex in indices {
            // Counts live one slot ahead so the prefix sum yields start offsets.
            let count = &mut offsets[*vertex as usize + 1];
            if *count < MAX_FACES_PER_VERTEX {
                *count += 1;
            }
        }
    }
    for i in 1..offsets.len() {
        offsets[i] += offsets[i - 1];
    }
    let mut fill = offsets.clone();
    let mut adjacency = vec![0u32; offsets[offsets.len() - 1] as usize];
    for (index, (_, indices, _)) in normals.iter().enumerate() {
        for vertex in indices {
            let v = *vertex as usize;
            if fill[v] < offsets[v + 1] {
                adjacency[fill[v] as usize] = index as u32;
                fill[v] += 1;
            }
        }
    }
    // Same plate rule as `gh_nodes::overhang`: the mesh's lowest Z.
    let lowest = mesh
        .vertices
        .iter()
        .map(|p| p[2])
        .fold(f64::INFINITY, f64::min);
    scene.triangles.reserve(normals.len());
    for (face, indices, p) in &normals {
        let plate = p.iter().all(|v| (v[2] - lowest).abs() < 1.0e-6);
        let corner_normals = std::array::from_fn(|i| {
            let v = indices[i] as usize;
            let mut sum = [0.0; 3];
            for index in &adjacency[offsets[v] as usize..offsets[v + 1] as usize] {
                let n = normals[*index as usize].0;
                if dot(n, *face) > 0.70 {
                    sum = add(sum, n);
                }
            }
            if dot(sum, sum) < 1.0e-20 {
                *face
            } else {
                normalize(sum)
            }
        });
        scene.triangles.push(WorldTriangle {
            p: *p,
            normals: corner_normals,
            face: *face,
            plate,
            node_id,
            selected,
        });
    }
}

/// The pre-optimisation implementation, kept to prove the flat table is equivalent.
#[cfg(test)]
fn add_mesh_reference(scene: &mut Scene, mesh: &Mesh, node_id: u64, selected: bool) {
    scene.total_triangles = scene.total_triangles.saturating_add(mesh.triangles.len());
    let remaining = MAX_TRIANGLES.saturating_sub(scene.triangles.len());
    if remaining == 0 {
        scene.reduced = true;
        return;
    }
    for index in nodes::mesh_gpu::preview::sample_indices(mesh.vertices.len(), MAX_BOUND_SAMPLES) {
        scene.include(mesh.vertices[index]);
    }
    if mesh.triangles.len() > remaining {
        scene.reduced = true;
    }

    // Bounded, per-vertex adjacency allows smooth faces while preserving hard
    // creases. Normals are only built when the source Arc changes.
    let mut normals: Vec<(V3, [u32; 3], [V3; 3])> = Vec::new();
    let mut adjacency = std::collections::HashMap::<u32, Vec<usize>>::new();
    for index in nodes::mesh_gpu::preview::sample_indices(mesh.triangles.len(), remaining) {
        let indices = &mesh.triangles[index];
        let Some(&a) = mesh.vertices.get(indices[0] as usize) else {
            scene.invalid += 1;
            continue;
        };
        let Some(&b) = mesh.vertices.get(indices[1] as usize) else {
            scene.invalid += 1;
            continue;
        };
        let Some(&c) = mesh.vertices.get(indices[2] as usize) else {
            scene.invalid += 1;
            continue;
        };
        if !valid(a) || !valid(b) || !valid(c) {
            scene.invalid += 1;
            continue;
        }
        scene.include(a);
        scene.include(b);
        scene.include(c);
        let normal = cross(sub(b, a), sub(c, a));
        let length = dot(normal, normal).sqrt();
        if !length.is_finite() || length < 1.0e-24 {
            scene.invalid += 1;
            continue;
        }
        let index = normals.len();
        normals.push((mul(normal, 1.0 / length), *indices, [a, b, c]));
        for vertex in indices {
            let list = adjacency.entry(*vertex).or_default();
            if list.len() < 48 {
                list.push(index);
            }
        }
    }
    // Same plate rule as `gh_nodes::overhang`: the mesh's lowest Z.
    let lowest = mesh
        .vertices
        .iter()
        .map(|p| p[2])
        .fold(f64::INFINITY, f64::min);
    for (face, indices, p) in &normals {
        let plate = p.iter().all(|v| (v[2] - lowest).abs() < 1.0e-6);
        let corner_normals = std::array::from_fn(|i| {
            let mut sum = [0.0; 3];
            if let Some(neighbors) = adjacency.get(&indices[i]) {
                for index in neighbors {
                    let n = normals[*index].0;
                    if dot(n, *face) > 0.70 {
                        sum = add(sum, n);
                    }
                }
            }
            if dot(sum, sum) < 1.0e-20 {
                *face
            } else {
                normalize(sum)
            }
        });
        scene.triangles.push(WorldTriangle {
            p: *p,
            normals: corner_normals,
            face: *face,
            plate,
            node_id,
            selected,
        });
    }
}

/// Keeps `cap` evenly spaced items in their original order. Lists within `cap` are returned unchanged.
fn thin_evenly<T>(items: Vec<T>, cap: usize) -> Vec<T> {
    let len = items.len();
    if len <= cap {
        return items;
    }
    // `len > cap` makes `i * len / cap` strictly increasing, so no index repeats.
    let mut kept = Vec::with_capacity(cap);
    let mut next = 0usize;
    for (index, item) in items.into_iter().enumerate() {
        if next < cap && index == next * len / cap {
            kept.push(item);
            next += 1;
        }
    }
    kept
}

/// Conservative raster LOD. Large/uncertain triangles take the normal path.
/// For micro triangles, use the raster's own depth/coverage predicate at every
/// sample it could visit. A miss cannot change RGBA, depth, or owner buffers.
/// This deliberately does not use a geometric bounding-box-only rejection:
/// floating-point edge rules and boundary pixels must match the raster.
fn raster_triangle_may_cover_sample(v: [RasterVertex; 3], size: [usize; 2]) -> bool {
    if !v.iter().all(|p| p.x.is_finite() && p.y.is_finite()) {
        return true;
    }
    if size.contains(&0) {
        return false;
    }
    let [a, b, c] = v;
    let min_x = a.x.min(b.x).min(c.x);
    let max_x = a.x.max(b.x).max(c.x);
    let min_y = a.y.min(b.y).min(c.y);
    let max_y = a.y.max(b.y).max(c.y);
    if max_x - min_x > LOD_MAX_RASTER_EXTENT || max_y - min_y > LOD_MAX_RASTER_EXTENT {
        return true;
    }
    let last_x = (size[0] as f32 - 1.0).max(0.0);
    let last_y = (size[1] as f32 - 1.0).max(0.0);
    let x0 = min_x.floor().clamp(0.0, last_x) as usize;
    let x1 = max_x.ceil().clamp(0.0, last_x) as usize;
    let y0 = min_y.floor().clamp(0.0, last_y) as usize;
    let y1 = max_y.ceil().clamp(0.0, last_y) as usize;
    (y0..=y1).any(|y| {
        (x0..=x1).any(|x| nodes::raster::sample_key(v, x as f32 + 0.5, y as f32 + 0.5).is_some())
    })
}

fn paint_grid(
    shapes: &mut Vec<Shape>,
    camera: Camera,
    span: f64,
    z: f64,
    dark: bool,
    show_axes: bool,
) {
    let desired = (span / 13.0).max(1.0e-9);
    let power = 10.0_f64.powf(desired.log10().floor());
    let fraction = desired / power;
    let step = power
        * if fraction < 2.0 {
            1.0
        } else if fraction < 5.0 {
            2.0
        } else {
            5.0
        };
    let cx = (camera.target[0] / step).round() * step;
    let cy = (camera.target[1] / step).round() * step;
    let radius = 26.0 * step;
    for i in -26_i32..=26 {
        let offset = f64::from(i) * step;
        let alpha = ((1.0 - f64::from(i.abs()) / 34.0) * if dark { 27.0 } else { 37.0 }) as u8;
        let color = if dark {
            Color32::from_rgba_unmultiplied(166, 193, 203, alpha)
        } else {
            Color32::from_rgba_unmultiplied(102, 132, 145, alpha)
        };
        let width = if i % 5 == 0 { 0.85 } else { 0.55_f32 };
        shapes.push(Shape::line_segment(
            [
                camera.project([cx + offset, cy - radius, z]),
                camera.project([cx + offset, cy + radius, z]),
            ],
            Stroke::new(width, color),
        ));
        shapes.push(Shape::line_segment(
            [
                camera.project([cx - radius, cy + offset, z]),
                camera.project([cx + radius, cy + offset, z]),
            ],
            Stroke::new(width, color),
        ));
    }
    if !show_axes {
        return;
    }
    let axis_alpha = if dark { 66 } else { 83 };
    shapes.push(Shape::line_segment(
        [
            camera.project([cx - radius, 0.0, z]),
            camera.project([cx + radius, 0.0, z]),
        ],
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(190, 105, 96, axis_alpha),
        ),
    ));
    shapes.push(Shape::line_segment(
        [
            camera.project([0.0, cy - radius, z]),
            camera.project([0.0, cy + radius, z]),
        ],
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(85, 149, 121, axis_alpha),
        ),
    ));
}

fn paint_shadow(shapes: &mut Vec<Shape>, camera: Camera, bounds: Bounds, z: f64, dark: bool) {
    if camera.eye[2] <= 0.04 {
        return;
    }
    let center = bounds.center();
    let rx = ((bounds.max[0] - bounds.min[0]) * 0.58).max(0.2);
    let ry = ((bounds.max[1] - bounds.min[1]) * 0.58).max(0.2);
    for layer in (0..7).rev() {
        let scale = 1.0 + f64::from(layer) * 0.10;
        let points: Vec<_> = (0..48)
            .map(|i| {
                let t = f64::from(i) / 48.0 * TAU;
                camera.project([
                    center[0] + t.cos() * rx * scale,
                    center[1] + t.sin() * ry * scale,
                    z,
                ])
            })
            .collect();
        shapes.push(Shape::convex_polygon(
            points,
            Color32::from_black_alpha(if dark { 7 } else { 4 }),
            Stroke::NONE,
        ));
    }
}

/// Build plate: a tinted floor with a 10 mm grid and an outline, plus the
/// build volume's edges. Red when the model is larger than the volume.
fn paint_bed(
    under: &mut Vec<Shape>,
    over: &mut Vec<Shape>,
    camera: Camera,
    plan: BedPlan,
    show_grid: bool,
    dark: bool,
) {
    let [w, d, h] = plan.volume;
    let [cx, cy] = plan.center;
    let z = plan.ground;
    let (x0, x1) = (cx - w * 0.5, cx + w * 0.5);
    let (y0, y1) = (cy - d * 0.5, cy + d * 0.5);
    let accent = match (plan.fits, dark) {
        (true, true) => Color32::from_rgb(120, 205, 180),
        (true, false) => Color32::from_rgb(28, 128, 106),
        (false, _) => Color32::from_rgb(222, 58, 48),
    };
    let fill = if plan.fits {
        Color32::from_rgba_unmultiplied(28, 158, 125, if dark { 16 } else { 12 })
    } else {
        Color32::from_rgba_unmultiplied(222, 58, 48, 30)
    };
    let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|[x, y]| camera.project([x, y, z]));
    under.push(Shape::convex_polygon(corners.to_vec(), fill, Stroke::NONE));

    if show_grid {
        let grid = accent.gamma_multiply(0.35);
        let lines_x = ((w / BED_GRID_MM).floor() as usize).min(200);
        for i in 0..=lines_x {
            let x = x0 + i as f64 * BED_GRID_MM;
            let width: f32 = if i % 5 == 0 { 0.9 } else { 0.5 };
            segment(
                under,
                camera,
                [x, y0, z],
                [x, y1, z],
                Stroke::new(width, grid),
            );
        }
        let lines_y = ((d / BED_GRID_MM).floor() as usize).min(200);
        for i in 0..=lines_y {
            let y = y0 + i as f64 * BED_GRID_MM;
            let width: f32 = if i % 5 == 0 { 0.9 } else { 0.5 };
            segment(
                under,
                camera,
                [x0, y, z],
                [x1, y, z],
                Stroke::new(width, grid),
            );
        }
    }
    let outline = Stroke::new(1.4_f32, accent);
    for (a, b) in [
        ([x0, y0], [x1, y0]),
        ([x1, y0], [x1, y1]),
        ([x1, y1], [x0, y1]),
        ([x0, y1], [x0, y0]),
    ] {
        segment(under, camera, [a[0], a[1], z], [b[0], b[1], z], outline);
    }

    let edge = Stroke::new(0.9_f32, accent.gamma_multiply(0.6));
    for [x, y] in [[x0, y0], [x1, y0], [x1, y1], [x0, y1]] {
        segment(over, camera, [x, y, z], [x, y, z + h], edge);
    }
    for (a, b) in [
        ([x0, y0], [x1, y0]),
        ([x1, y0], [x1, y1]),
        ([x1, y1], [x0, y1]),
        ([x0, y1], [x0, y0]),
    ] {
        segment(over, camera, [a[0], a[1], z + h], [b[0], b[1], z + h], edge);
    }
}

fn segment(shapes: &mut Vec<Shape>, camera: Camera, a: V3, b: V3, stroke: Stroke) {
    shapes.push(Shape::line_segment(
        [camera.project(a), camera.project(b)],
        stroke,
    ));
}

/// Map egui points to the actual texture dimensions, not the pre-rounding
/// scale. The texture is painted across the entire viewport rectangle.
fn raster_position(rect: Rect, size: [usize; 2], p: Pos2) -> Pos2 {
    Pos2::new(
        (p.x - rect.min.x) * (size[0] as f32 / rect.width()),
        (p.y - rect.min.y) * (size[1] as f32 / rect.height()),
    )
}

/// Supersampling scale for the z-buffer: the screen's pixel density, lowered
/// when the window is so large that the pixel budget would be exceeded.
fn raster_scale(rect: Rect, pixels_per_point: f32) -> f32 {
    let ppp = pixels_per_point.max(1.0);
    let pixels = rect.width() * rect.height() * ppp * ppp;
    let budget = MAX_RASTER_PIXELS as f32;
    if pixels <= budget {
        ppp
    } else {
        (ppp * (budget / pixels).sqrt()).max(0.5)
    }
}

/// Apply the final cap after floating-point scale and integer rounding.
fn raster_dimensions(rect: Rect, scale: f32) -> [usize; 2] {
    let mut width = (rect.width() * scale).round().max(1.0) as usize;
    let mut height = (rect.height() * scale).round().max(1.0) as usize;
    if width.saturating_mul(height) > MAX_RASTER_PIXELS {
        let ratio = (MAX_RASTER_PIXELS as f64 / (width as f64 * height as f64)).sqrt();
        width = (width as f64 * ratio).floor().max(1.0) as usize;
        height = (height as f64 * ratio).floor().max(1.0) as usize;
        // A very thin view can round one side up to 1; enforce the cap in
        // integer space even when that prevents an exact aspect ratio.
        if width >= height {
            width = width.min(MAX_RASTER_PIXELS / height);
        } else {
            height = height.min(MAX_RASTER_PIXELS / width);
        }
    }
    let longest = width.max(height);
    if longest > MAX_RASTER_SIDE {
        let ratio = MAX_RASTER_SIDE as f64 / longest as f64;
        width = ((width as f64 * ratio).floor() as usize).clamp(1, MAX_RASTER_SIDE);
        height = ((height as f64 * ratio).floor() as usize).clamp(1, MAX_RASTER_SIDE);
    }
    [width, height]
}

fn mesh_state(report: &ExportReport) -> String {
    if report.is_closed() {
        return "閉じた多様体".to_owned();
    }
    let problems: Vec<_> = [
        ("境界", report.open_edges, "辺"),
        ("非多様体", report.non_manifold_edges, "辺"),
        ("向きの不整合", report.inconsistent_edges, "辺"),
        ("非多様体", report.non_manifold_vertices, "頂点"),
        ("重複", report.duplicate_faces, "面"),
        ("退化", report.degenerate_triangles, "面"),
    ]
    .into_iter()
    .filter(|(_, count, _)| *count > 0)
    .map(|(label, count, unit)| format!("{label} {count} {unit}"))
    .collect();
    if problems.is_empty() {
        "面なし".to_owned()
    } else {
        format!("要確認（{}）", problems.join("・"))
    }
}

fn background(rect: Rect, dark: bool) -> Shape {
    let top = if dark {
        Color32::from_rgb(29, 40, 47)
    } else {
        Color32::from_rgb(242, 246, 246)
    };
    let bottom = if dark {
        Color32::from_rgb(19, 29, 36)
    } else {
        Color32::from_rgb(224, 233, 235)
    };
    let mut mesh = egui::Mesh::default();
    for (pos, color) in [
        (rect.left_top(), top),
        (rect.right_top(), top),
        (rect.right_bottom(), bottom),
        (rect.left_bottom(), bottom),
    ] {
        mesh.vertices.push(egui::epaint::Vertex {
            pos,
            uv: egui::epaint::WHITE_UV,
            color,
        });
    }
    mesh.indices = vec![0, 1, 2, 0, 2, 3];
    Shape::mesh(mesh)
}

fn surface_color(kind: SurfaceKind, dark: bool, brightness: f64, wireframe: bool) -> Color32 {
    let base = match kind {
        SurfaceKind::Overhang => [236.0, 138.0, 52.0],
        SurfaceKind::Selected => [110.0, 195.0, 169.0],
        SurfaceKind::Normal if dark => [157.0, 185.0, 199.0],
        SurfaceKind::Normal => [170.0, 191.0, 202.0],
    };
    let rgb = base.map(|c: f64| (c * brightness).clamp(0.0, 255.0) as u8);
    Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], if wireframe { 100 } else { 255 })
}

/// Select from the same bounded primitives as the preview. Keep off-screen
/// vertices so panning out of view cannot make a partially enclosed node fit.
fn screen_geometry(scene: &Scene, camera: Camera) -> Vec<ScreenGeometry> {
    let mut shapes = std::collections::BTreeMap::<u64, ScreenGeometry>::new();
    let finite = |p: Pos2| p.x.is_finite() && p.y.is_finite();
    for point in &scene.points {
        let p = camera.project(point.p);
        if finite(p) {
            shapes.entry(point.node_id).or_default().points.push(p);
        }
    }
    for segment in &scene.segments {
        let [a, b] = [segment.a, segment.b].map(|p| camera.project(p));
        if finite(a) && finite(b) {
            let shape = shapes.entry(segment.node_id).or_default();
            shape.points.extend([a, b]);
            shape.edges.push([a, b]);
        }
    }
    // Rectangle selection uses all retained scene triangles, regardless of
    // raster LOD or whether a subpixel face covers a texture sample.
    for triangle in &scene.triangles {
        let p = triangle.p.map(|v| camera.project(v));
        if !p.into_iter().all(finite) {
            continue;
        }
        let [a, b, c] = p;
        let shape = shapes.entry(triangle.node_id).or_default();
        shape.points.extend(p);
        shape.edges.extend([[a, b], [b, c], [c, a]]);
        shape.triangles.push(p);
    }
    shapes
        .into_iter()
        .map(|(node_id, mut shape)| {
            shape.node_id = node_id;
            shape
        })
        .collect()
}

/// A box drag owns one primary press; a new press or multiple releases in
/// the same frame cannot be reliably matched to that ownership by egui.
fn unique_box_release(events: &[egui::Event]) -> Option<(Pos2, egui::Modifiers)> {
    let mut release = None;
    for event in events {
        if let egui::Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        } = event
        {
            if *pressed || release.is_some() || !pos.x.is_finite() || !pos.y.is_finite() {
                return None;
            }
            release = Some((*pos, *modifiers));
        }
    }
    release
}

fn box_select_sense(start: Pos2, current: Pos2) -> BoxSelectSense {
    if current.x >= start.x {
        BoxSelectSense::Contains
    } else {
        BoxSelectSense::Intersects
    }
}

fn box_select_mode(shift: bool, ctrl: bool) -> BoxSelectMode {
    if shift {
        BoxSelectMode::Add
    } else if ctrl {
        BoxSelectMode::Subtract
    } else {
        BoxSelectMode::Replace
    }
}

/// Node IDs whose screen geometry qualifies for `rect`.
fn box_selects_nodes(
    geometry: &[ScreenGeometry],
    rect: Rect,
    sense: BoxSelectSense,
) -> BTreeSet<u64> {
    geometry
        .iter()
        .filter(|shape| screen_geometry_selected(shape, rect, sense))
        .map(|shape| shape.node_id)
        .collect()
}

fn screen_geometry_selected(shape: &ScreenGeometry, rect: Rect, sense: BoxSelectSense) -> bool {
    let Some(first) = shape.points.first().copied() else {
        return false;
    };
    let mut min = first;
    let mut max = first;
    for p in &shape.points[1..] {
        min.x = min.x.min(p.x);
        min.y = min.y.min(p.y);
        max.x = max.x.max(p.x);
        max.y = max.y.max(p.y);
    }
    match sense {
        // A convex rectangle contains every edge and triangle when it contains
        // every vertex, so the bounding box is an exact early-out too.
        BoxSelectSense::Contains => {
            rect.min.x <= min.x && rect.min.y <= min.y && max.x <= rect.max.x && max.y <= rect.max.y
        }
        BoxSelectSense::Intersects => {
            if max.x < rect.min.x || rect.max.x < min.x || max.y < rect.min.y || rect.max.y < min.y
            {
                return false;
            }
            if shape.points.iter().any(|p| rect.contains(*p)) {
                return true;
            }
            if shape
                .edges
                .iter()
                .any(|edge| segment_intersects_rect(edge[0], edge[1], rect))
            {
                return true;
            }
            // A large triangle can cover the rectangle without any vertex
            // inside it or any edge crossing a rectangle edge.
            let [a, b, c, d] = [
                rect.left_top(),
                rect.right_top(),
                rect.right_bottom(),
                rect.left_bottom(),
            ];
            shape.triangles.iter().any(|triangle| {
                [a, b, c, d]
                    .iter()
                    .any(|p| box_triangle_contains(*p, *triangle))
            })
        }
    }
}

// Widen before subtracting, so screen-space f32 coordinates are not
// rounded again while computing orientation. No pixel-sized area tolerance:
// marquee selection tests projected geometry, not a click's pick aperture.
fn box_orientation(a: Pos2, b: Pos2, p: Pos2) -> f64 {
    let x = f64::from(b.x) - f64::from(a.x);
    let y = f64::from(b.y) - f64::from(a.y);
    x * (f64::from(p.y) - f64::from(a.y)) - y * (f64::from(p.x) - f64::from(a.x))
}

fn segment_intersects_rect(a: Pos2, b: Pos2, rect: Rect) -> bool {
    // Separating axes of a segment and an axis-aligned rectangle: X, Y,
    // and the segment's normal. Closed boundaries count as intersections.
    if a.x.max(b.x) < rect.min.x
        || a.y.max(b.y) < rect.min.y
        || a.x.min(b.x) > rect.max.x
        || a.y.min(b.y) > rect.max.y
    {
        return false;
    }
    let sides = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ]
    .map(|p| box_orientation(a, b, p));
    sides.iter().any(|&s| s >= 0.0) && sides.iter().any(|&s| s <= 0.0)
}

fn box_triangle_contains(p: Pos2, v: [Pos2; 3]) -> bool {
    let area = box_orientation(v[0], v[1], v[2]);
    let sides = [
        box_orientation(v[0], v[1], p),
        box_orientation(v[1], v[2], p),
        box_orientation(v[2], v[0], p),
    ];
    // Degenerate projected triangles have only their already-tested edges.
    if area > 0.0 {
        sides.iter().all(|&s| s >= 0.0)
    } else if area < 0.0 {
        sides.iter().all(|&s| s <= 0.0)
    } else {
        false
    }
}

fn paint_box_selection(
    painter: &egui::Painter,
    clip: Rect,
    area: Rect,
    sense: BoxSelectSense,
    mode: BoxSelectMode,
    count: usize,
) {
    let color = match sense {
        BoxSelectSense::Contains => theme::box_select_contains(),
        BoxSelectSense::Intersects => theme::box_select_intersects(),
    };
    painter.rect_filled(area, 0.0, color.gamma_multiply(0.10));
    let stroke = Stroke::new(1.4_f32, color);
    match sense {
        BoxSelectSense::Contains => {
            painter.rect_stroke(area, 0.0, stroke, egui::StrokeKind::Inside);
        }
        BoxSelectSense::Intersects => {
            let path = [
                area.left_top(),
                area.right_top(),
                area.right_bottom(),
                area.left_bottom(),
                area.left_top(),
            ];
            painter.extend(Shape::dashed_line(&path, stroke, 6.0, 4.0));
        }
    }
    let direction = match sense {
        BoxSelectSense::Contains => "完全包含",
        BoxSelectSense::Intersects => "交差",
    };
    let combine = match mode {
        BoxSelectMode::Replace => "",
        BoxSelectMode::Add => " · Shift: 追加",
        BoxSelectMode::Subtract => " · Ctrl: 除外",
    };
    let label = format!("{count} 個のノード · {direction}{combine}");
    let (pos, align) = if area.min.y - clip.min.y > 22.0 {
        (
            Pos2::new(area.min.x + 4.0, area.min.y - 5.0),
            Align2::LEFT_BOTTOM,
        )
    } else {
        (area.min + Vec2::new(4.0, 4.0), Align2::LEFT_TOP)
    };
    painter.text(pos, align, label, FontId::proportional(11.0), color);
}

fn in_triangle(p: Pos2, v: [Pos2; 3]) -> bool {
    let cross2 = |a: Vec2, b: Vec2| a.x * b.y - a.y * b.x;
    let area = cross2(v[1] - v[0], v[2] - v[0]);
    if area.abs() < 0.01 {
        return false;
    }
    let a = cross2(v[1] - v[0], p - v[0]);
    let b = cross2(v[2] - v[1], p - v[1]);
    let c = cross2(v[0] - v[2], p - v[2]);
    (a >= -0.01 && b >= -0.01 && c >= -0.01) || (a <= 0.01 && b <= 0.01 && c <= 0.01)
}

fn segment_distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let length = ab.length_sq();
    if length < 1.0e-12 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / length).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

fn valid(p: V3) -> bool {
    p.iter().all(|v| v.is_finite() && v.abs() <= MAX_COORDINATE)
}
fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn normalize(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l > 1.0e-20 {
        mul(a, 1.0 / l)
    } else {
        [0.0, 0.0, 1.0]
    }
}

#[cfg(test)]
#[path = "viewport_resize_tests.rs"]
mod viewport_resize_tests;

#[cfg(test)]
mod box_select_tests {
    use super::*;

    fn selection_rect() -> Rect {
        Rect::from_min_max(Pos2::new(10., 10.), Pos2::new(100., 100.))
    }

    fn shape(
        node_id: u64,
        points: &[[f32; 2]],
        edges: &[[[f32; 2]; 2]],
        triangles: &[[[f32; 2]; 3]],
    ) -> ScreenGeometry {
        let point = |p: [f32; 2]| Pos2::new(p[0], p[1]);
        ScreenGeometry {
            node_id,
            points: points.iter().map(|p| point(*p)).collect(),
            edges: edges.iter().map(|e| [point(e[0]), point(e[1])]).collect(),
            triangles: triangles
                .iter()
                .map(|t| [point(t[0]), point(t[1]), point(t[2])])
                .collect(),
        }
    }

    #[test]
    fn contains_requires_every_vertex_inside() {
        let inside = shape(
            1,
            &[[20., 20.], [40., 40.]],
            &[[[20., 20.], [40., 40.]]],
            &[],
        );
        let partial = shape(
            2,
            &[[20., 20.], [120., 40.]],
            &[[[20., 20.], [120., 40.]]],
            &[],
        );
        let outside = shape(3, &[[200., 200.]], &[], &[]);
        let geometry = [inside, partial, outside];
        assert_eq!(
            box_selects_nodes(&geometry, selection_rect(), BoxSelectSense::Contains),
            BTreeSet::from([1])
        );
        assert_eq!(
            box_selects_nodes(&geometry, selection_rect(), BoxSelectSense::Intersects),
            BTreeSet::from([1, 2])
        );
    }

    #[test]
    fn crossing_edge_without_a_vertex_inside_is_an_intersection() {
        let crossing = shape(
            4,
            &[[0., 50.], [200., 50.]],
            &[[[0., 50.], [200., 50.]]],
            &[],
        );
        assert!(!screen_geometry_selected(
            &crossing,
            selection_rect(),
            BoxSelectSense::Contains
        ));
        assert!(screen_geometry_selected(
            &crossing,
            selection_rect(),
            BoxSelectSense::Intersects
        ));
    }

    #[test]
    fn triangle_covering_the_rectangle_is_an_intersection() {
        let triangle = shape(
            5,
            &[[-50., -50.], [250., -50.], [-50., 250.]],
            &[
                [[-50., -50.], [250., -50.]],
                [[250., -50.], [-50., 250.]],
                [[-50., 250.], [-50., -50.]],
            ],
            &[[[-50., -50.], [250., -50.], [-50., 250.]]],
        );
        assert!(!screen_geometry_selected(
            &triangle,
            selection_rect(),
            BoxSelectSense::Contains
        ));
        assert!(screen_geometry_selected(
            &triangle,
            selection_rect(),
            BoxSelectSense::Intersects
        ));
    }

    #[test]
    fn empty_items_are_ignored_and_duplicate_nodes_select_once() {
        let duplicate_a = shape(7, &[[20., 20.]], &[], &[]);
        let duplicate_b = shape(7, &[[30., 30.]], &[], &[]);
        let empty = ScreenGeometry {
            node_id: 8,
            ..ScreenGeometry::default()
        };
        let nodes = box_selects_nodes(
            &[duplicate_a, duplicate_b, empty],
            selection_rect(),
            BoxSelectSense::Contains,
        );
        assert_eq!(nodes, BTreeSet::from([7]));
    }

    #[test]
    fn selection_mode_follows_the_modifier_keys() {
        assert_eq!(box_select_mode(false, false), BoxSelectMode::Replace);
        assert_eq!(box_select_mode(true, false), BoxSelectMode::Add);
        assert_eq!(box_select_mode(false, true), BoxSelectMode::Subtract);
        assert_eq!(
            box_select_sense(Pos2::new(10., 20.), Pos2::new(80., 40.)),
            BoxSelectSense::Contains
        );
        assert_eq!(
            box_select_sense(Pos2::new(80., 20.), Pos2::new(10., 40.)),
            BoxSelectSense::Intersects
        );
    }
}

#[cfg(test)]
mod box_select_gesture_tests {
    use super::*;
    use nodes::model::Curve;

    const POINT_NODE: u64 = 1;
    const CURVE_NODE: u64 = 2;

    struct BoxGestureFixture {
        ctx: egui::Context,
        view: Viewport,
        items: Vec<PreviewItem>,
        point: Pos2,
        picked: Option<u64>,
        /// Explicit input clock, so separate presses never merge into an
        /// egui double click (egui otherwise advances 1/60 s per frame).
        time: f64,
    }

    #[test]
    fn passive_orientation_cube_hover_keeps_the_measurement_anchor() {
        let mut fixture = BoxGestureFixture::new();
        let no = egui::Modifiers::NONE;
        fixture.view.snap.enable_for_test();
        fixture.view.show_grid = false;
        fixture.view.show_orientation_cube = true;
        fixture.frame(no, vec![]);
        let viewport = fixture.view.test_viewport_rect().unwrap();
        let widget = orientation::region(viewport).unwrap().center();
        let a = fixture.view.test_project([0., 0., 0.]).unwrap();
        let b = fixture.view.test_project([60., 0., 0.]).unwrap();
        fixture.view.precision_measure.begin_capture();
        fixture.press(a, no);
        fixture.release(a, no);
        assert!(fixture.view.precision_measure.capturing());
        let camera = (
            fixture.view.yaw,
            fixture.view.pitch,
            fixture.view.generation,
        );

        fixture.frame(no, vec![egui::Event::PointerMoved(widget)]);
        assert_eq!(
            (
                fixture.view.yaw,
                fixture.view.pitch,
                fixture.view.generation
            ),
            camera
        );
        assert!(
            fixture.view.precision_measure.capturing(),
            "passive cube hover canceled an unfinished measurement"
        );
        assert!(fixture.picked.is_none());

        fixture.press(b, no);
        fixture.release(b, no);
        assert_eq!(fixture.view.precision_measure.captured_value(), Some(60.));
        assert!(fixture.picked.is_none());
    }

    #[test]
    fn genuine_orientation_cube_press_still_cancels_measurement() {
        let mut fixture = BoxGestureFixture::new();
        let no = egui::Modifiers::NONE;
        fixture.view.set_view("front");
        fixture.view.snap.enable_for_test();
        fixture.view.show_grid = false;
        fixture.view.show_orientation_cube = true;
        fixture.frame(no, vec![]);
        let viewport = fixture.view.test_viewport_rect().unwrap();
        let widget = orientation::region(viewport).unwrap().center() + Vec2::new(14., -14.);
        let a = fixture.view.test_project([0., 0., 0.]).unwrap();
        fixture.view.precision_measure.begin_capture();
        fixture.press(a, no);
        fixture.release(a, no);
        assert!(fixture.view.precision_measure.capturing());
        let before = (
            fixture.view.yaw,
            fixture.view.pitch,
            fixture.view.generation,
        );
        fixture.frame(no, vec![egui::Event::PointerMoved(widget)]);
        assert!(fixture.view.precision_measure.capturing());
        fixture.press(widget, no);
        assert!(!fixture.view.precision_measure.capturing());
        assert_eq!(fixture.view.precision_measure.captured_value(), None);
        assert_eq!(
            (
                fixture.view.yaw,
                fixture.view.pitch,
                fixture.view.generation
            ),
            before
        );
        assert!(fixture.picked.is_none());
        fixture.release(widget, no);
        assert!((fixture.view.yaw + FRAC_PI_4).abs() < 1e-12);
        assert!((fixture.view.pitch - (1_f64 / 2_f64.sqrt()).atan()).abs() < 1e-12);
        assert!(!fixture.view.precision_measure.capturing());
        assert!(fixture.picked.is_none());
    }

    #[test]
    fn measurement_clicks_use_snap_candidates_without_selecting_nodes() {
        let mut fixture = BoxGestureFixture::new();
        fixture.view.snap.enable_for_test();
        fixture.view.precision_measure.begin_capture();
        let first = fixture.point;
        let second = fixture.view.test_project([60., 0., 0.]).unwrap();
        let ctrl = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        fixture.press(second, ctrl);
        fixture.release(second, ctrl);
        assert!(fixture.view.precision_measure.capturing());
        assert!(fixture.view.precision_measure.captured_value().is_none());
        assert!(fixture.picked.is_none());
        fixture.press(first, egui::Modifiers::NONE);
        fixture.release(first, egui::Modifiers::NONE);
        assert!(fixture.view.precision_measure.capturing());
        assert!(fixture.picked.is_none());
        fixture.press(second, egui::Modifiers::NONE);
        fixture.release(second, egui::Modifiers::NONE);
        assert_eq!(fixture.view.precision_measure.captured_value(), Some(60.0));
        assert!(!fixture.view.precision_measure.capturing());
        assert!(fixture.picked.is_none());
        assert!(fixture.view.pending_box_selection.is_none());
        fixture.press(first, egui::Modifiers::NONE);
        fixture.release(first, egui::Modifiers::NONE);
        assert_eq!(fixture.picked, Some(POINT_NODE));
    }

    #[test]
    fn measurement_cannot_capture_an_endpoint_behind_the_active_section() {
        let mut f = BoxGestureFixture::new();
        let no = egui::Modifiers::NONE;
        f.view.snap.enable_for_test();
        f.view.show_grid = false;
        f.view.section.enabled = true;
        f.view.section.axis = section_display::Axis::X;
        f.view.section.position = 0.;
        f.view.section.keep_positive = true;
        f.frame(no, vec![]);
        let origin = f.view.test_project([0., 0., 0.]).unwrap();
        let hidden = f.view.test_project([-60., 0., 0.]).unwrap();
        let visible = f.view.test_project([60., 0., 0.]).unwrap();
        let area = f.view.test_viewport_rect().unwrap();
        assert!(area.contains(origin) && area.contains(hidden) && area.contains(visible));
        assert!(hidden.distance(origin) > 20.);
        let mut segments = f
            .view
            .display_scene()
            .segments
            .iter()
            .filter(|s| s.node_id == CURVE_NODE);
        let kept = segments
            .next()
            .expect("the positive part remains a drawn curve");
        assert!(kept.a[0] >= 0. && kept.b[0] >= 0.);
        assert!(segments.all(|s| s.a[0] >= 0. && s.b[0] >= 0.));
        assert!(f.view.pick(hidden).is_none());
        f.view.precision_measure.begin_capture();
        f.press(origin, no);
        f.release(origin, no);
        assert!(f.view.precision_measure.capturing());
        assert!(f.view.precision_measure.captured_value().is_none());
        f.press(hidden, no);
        f.release(hidden, no);
        assert_eq!(
            f.view.precision_measure.captured_value(),
            None,
            "measurement captured an endpoint hidden by the active section"
        );
        assert!(f.view.precision_measure.capturing());
        assert!(f.picked.is_none());
        f.press(visible, no);
        f.release(visible, no);
        assert_eq!(f.view.precision_measure.captured_value(), Some(60.));
        assert!(!f.view.precision_measure.capturing());
        assert!(f.picked.is_none());
    }

    #[test]
    fn section_flip_does_not_finish_a_measurement_with_a_now_hidden_anchor() {
        let mut f = BoxGestureFixture::new();
        let no = egui::Modifiers::NONE;
        f.view.snap.enable_for_test();
        f.view.show_grid = false;
        f.view.section.enabled = true;
        f.view.section.axis = section_display::Axis::X;
        f.view.section.position = 0.;
        f.view.section.keep_positive = true;
        f.frame(no, vec![]);
        let right = f.view.test_project([60., 0., 0.]).unwrap();
        let left = f.view.test_project([-60., 0., 0.]).unwrap();
        assert!(f.view.pick(right).is_some());
        assert!(f.view.pick(left).is_none());
        f.view.precision_measure.begin_capture();
        f.press(right, no);
        f.release(right, no);
        assert!(f.view.precision_measure.capturing());
        assert!(f.view.precision_measure.captured_value().is_none());

        f.view.section.keep_positive = false;
        f.frame(no, vec![]);
        assert!(f.view.pick(left).is_some());
        assert!(f.view.pick(right).is_none());
        f.press(left, no);
        f.release(left, no);
        assert_eq!(
            f.view.precision_measure.captured_value(),
            None,
            "the second click reused a now-hidden section measurement anchor"
        );
        assert!(f.view.precision_measure.capturing());
        let origin = f.view.test_project([0., 0., 0.]).unwrap();
        f.press(origin, no);
        f.release(origin, no);
        assert_eq!(f.view.precision_measure.captured_value(), Some(60.));
        assert!(!f.view.precision_measure.capturing());
    }

    #[test]
    fn section_adjustment_retains_visible_anchor_and_completed_value() {
        let mut f = BoxGestureFixture::new();
        let no = egui::Modifiers::NONE;
        f.view.snap.enable_for_test();
        f.view.show_grid = false;
        f.view.section.enabled = true;
        f.view.section.axis = section_display::Axis::X;
        f.view.section.position = 0.;
        f.view.section.keep_positive = true;
        f.frame(no, vec![]);
        let right = f.view.test_project([60., 0., 0.]).unwrap();
        let origin = f.view.test_project([0., 0., 0.]).unwrap();
        f.view.precision_measure.begin_capture();
        f.press(right, no);
        f.release(right, no);
        f.view.section.position = -1.;
        f.frame(no, vec![]);
        assert!(f.view.precision_measure.capturing());
        f.press(origin, no);
        f.release(origin, no);
        assert_eq!(f.view.precision_measure.captured_value(), Some(60.0));
        f.view.section.keep_positive = false;
        f.frame(no, vec![]);
        assert_eq!(f.view.precision_measure.captured_value(), Some(60.0));
        assert!(!f.view.precision_measure.capturing());
    }

    #[test]
    fn actual_grid_and_model_clicks_at_same_position_have_different_section_retention() {
        use nodes::object_snap::SnapKind;
        let no = egui::Modifiers::NONE;
        for kind in [SnapKind::Grid, SnapKind::Endpoint] {
            let mut f = BoxGestureFixture::new();
            f.items.push(PreviewItem {
                node_id: 3,
                tree: Tree::single(Value::Curve(Arc::new(Curve {
                    points: vec![[-40., 0., 0.], [-20., 0., 0.]],
                    closed: false,
                    geometry: None,
                }))),
                selected: false,
            });
            f.view.set_view("top");
            f.view.span = 220.;
            f.view.show_grid = true;
            f.view.snap.enable_only_for_test(kind);
            f.view.precision_measure.allow_approximate_for_test();
            f.view.section.enabled = true;
            f.view.section.axis = section_display::Axis::X;
            f.view.section.position = 0.;
            f.view.section.keep_positive = true;
            f.frame(no, vec![]);
            let right = f.view.test_project([60., 0., 0.]).unwrap();
            let left = f.view.test_project([-60., 0., 0.]).unwrap();
            let inner = f.view.test_project([-20., 0., 0.]).unwrap();
            assert!(f.view.pick(right).is_some() && f.view.pick(left).is_none());
            f.view.precision_measure.begin_capture();
            f.press(right, no);
            f.release(right, no);
            assert!(f.picked.is_none());
            assert!(f.view.precision_measure.capturing());
            assert_eq!(f.view.precision_measure.captured_value(), None);
            f.view.section.keep_positive = false;
            f.frame(no, vec![]);
            assert!(f.view.pick(left).is_some() && f.view.pick(right).is_none());
            f.press(left, no);
            f.release(left, no);
            assert!(f.picked.is_none());
            if kind == SnapKind::Grid {
                assert_eq!(
                    f.view.precision_measure.captured_value(),
                    Some(120.),
                    "the first displayed grid snap must survive section changes"
                );
            } else {
                assert_eq!(
                    f.view.precision_measure.captured_value(),
                    None,
                    "the now-hidden model snap at the identical world position must be dropped"
                );
                assert!(f.view.precision_measure.capturing());
                f.press(inner, no);
                f.release(inner, no);
                assert!(f.picked.is_none());
                assert_eq!(f.view.precision_measure.captured_value(), Some(40.));
            }
            assert!(!f.view.precision_measure.capturing());
        }
    }

    #[test]
    fn section_change_while_pressed_never_commits_an_occluded_measurement_target() {
        use nodes::object_snap::SnapKind;
        let mut f = BoxGestureFixture::new();
        let no = egui::Modifiers::NONE;
        let mesh = |node_id, vertices| PreviewItem {
            node_id,
            tree: Tree::single(Value::Mesh(Arc::new(Mesh {
                vertices,
                triangles: vec![[0, 1, 2]],
            }))),
            selected: false,
        };
        f.items = vec![
            mesh(41, vec![[0., 0., 0.], [60., 0., 0.], [0., 60., 0.]]),
            mesh(42, vec![[-40., -40., 1.], [40., -40., 1.], [0., 40., 3.]]),
            PreviewItem {
                node_id: 43,
                tree: Tree::single(Value::Point([0., -60., 0.])),
                selected: false,
            },
        ];
        f.view.set_view("top");
        f.view.span = 220.;
        f.view.show_grid = false;
        f.view.snap.enable_only_for_test(SnapKind::Vertex);
        f.view.section.enabled = true;
        f.view.section.axis = section_display::Axis::Z;
        f.view.section.position = 1.5;
        f.view.section.keep_positive = false;
        f.frame(no, vec![]);
        let same_generation = f.view.generation;
        let anchor = f.view.test_project([0., -60., 0.]).unwrap();
        let rear = f.view.test_project([0., 0., 0.]).unwrap();
        // Mesh vertices are explicitly approximate measurement candidates.
        f.view.precision_measure.allow_approximate_for_test();
        f.frame(no, vec![egui::Event::PointerMoved(rear)]);
        let before = f
            .view
            .snap
            .last_hit_for_test()
            .expect("the rear vertex must snap before the plane moves");
        assert_eq!(before.owner, Some(41));
        assert_eq!(before.position, [0., 0., 0.]);
        f.view.precision_measure.begin_capture();
        f.press(anchor, no);
        f.release(anchor, no);
        assert!(f.view.precision_measure.capturing() && f.picked.is_none());
        f.press(rear, no);
        f.view.section.position = 2.5;
        f.frame(no, vec![]);
        assert_eq!(f.view.generation, same_generation);
        f.release(rear, no);
        assert_eq!(
            f.view.precision_measure.captured_value(),
            None,
            "the pointer release committed a target now occluded by an initially clipped triangle"
        );
        assert!(f.view.precision_measure.capturing() && f.picked.is_none());
        f.view.section.position = 1.5;
        f.frame(no, vec![]);
        assert_eq!(f.view.generation, same_generation);
        f.press(rear, no);
        f.release(rear, no);
        assert_eq!(f.view.precision_measure.captured_value(), Some(60.));
        assert!(!f.view.precision_measure.capturing() && f.picked.is_none());
    }

    #[test]
    fn measurement_batched_release_uses_the_release_position_not_later_motion() {
        use nodes::object_snap::SnapKind;
        let mut f = BoxGestureFixture::new();
        let no = egui::Modifiers::NONE;
        f.items = [0., 30., 60.]
            .into_iter()
            .enumerate()
            .map(|(i, x)| PreviewItem {
                node_id: i as u64 + 10,
                tree: Tree::single(Value::Point([x, 0., 0.])),
                selected: false,
            })
            .collect();
        f.view.set_view("top");
        f.view.span = 220.;
        f.view.show_grid = false;
        f.view.snap.enable_only_for_test(SnapKind::Vertex);
        f.view.section.enabled = true;
        f.view.section.axis = section_display::Axis::X;
        f.view.section.position = 0.;
        f.view.section.keep_positive = true;
        f.frame(no, vec![]);
        let point = |view: &Viewport, x| view.test_project([x, 0., 0.]).unwrap();
        let first = point(&f.view, 0.);
        let moved = point(&f.view, 30.);
        let release = point(&f.view, 60.);
        assert!(first.distance(moved) > 20. && moved.distance(release) > 20.);
        f.view.precision_measure.begin_capture();
        f.press(first, no);
        f.release(first, no);
        assert!(f.view.precision_measure.capturing() && f.picked.is_none());
        f.press(release, no);
        f.frame(
            no,
            vec![
                egui::Event::PointerButton {
                    pos: release,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: no,
                },
                egui::Event::PointerMoved(moved),
            ],
        );
        assert!(f.picked.is_none());
        assert_eq!(
            f.view.precision_measure.captured_value(),
            Some(60.),
            "the measurement must use the physical primary release, not motion later in its input batch"
        );
        assert!(!f.view.precision_measure.capturing());
    }

    #[test]
    fn measurement_rejects_ambiguous_releases_without_losing_its_first_point() {
        use nodes::object_snap::SnapKind;
        let mut f = BoxGestureFixture::new();
        let no = egui::Modifiers::NONE;
        f.items = [0., 30., 60.]
            .into_iter()
            .enumerate()
            .map(|(i, x)| PreviewItem {
                node_id: i as u64 + 10,
                tree: Tree::single(Value::Point([x, 0., 0.])),
                selected: false,
            })
            .collect();
        f.view.set_view("top");
        f.view.span = 220.;
        f.view.show_grid = false;
        f.view.snap.enable_only_for_test(SnapKind::Vertex);
        f.frame(no, vec![]);
        let position = |view: &Viewport, x| view.test_project([x, 0., 0.]).unwrap();
        let first = position(&f.view, 0.);
        let target = position(&f.view, 60.);
        let other = position(&f.view, 30.);
        f.view.precision_measure.begin_capture();
        f.press(first, no);
        f.release(first, no);
        assert!(f.view.precision_measure.capturing());
        f.press(target, no);
        let release = |pos| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: no,
        };
        // The second up has no corresponding press; a single egui click
        // cannot prove which raw release was intended by the caller.
        f.frame(no, vec![release(target), release(other)]);
        assert!(f.view.precision_measure.capturing());
        assert_eq!(f.view.precision_measure.captured_value(), None);
        assert!(f.picked.is_none());
        // egui may treat the duplicate release as a double click and fit
        // the view. Retry the same world point using its current projection.
        f.frame(no, vec![]);
        let target_now = position(&f.view, 60.);
        f.press(target_now, no);
        f.release(target_now, no);
        assert_eq!(f.view.precision_measure.captured_value(), Some(60.));
        assert!(!f.view.precision_measure.capturing() && f.picked.is_none());
    }

    #[test]
    fn collapsed_window_focus_loss_does_not_finish_an_old_measurement_on_restore() {
        let none = egui::Modifiers::NONE;
        let seeded = || {
            let mut fixture = BoxGestureFixture::new();
            fixture.view.snap.enable_for_test();
            fixture.view.precision_measure.begin_capture();
            fixture.press(fixture.point, none);
            fixture.release(fixture.point, none);
            assert!(fixture.view.precision_measure.capturing());
            assert!(fixture.view.precision_measure.captured_value().is_none());
            assert!(fixture.picked.is_none());
            fixture
        };
        let click_second = |fixture: &mut BoxGestureFixture| {
            let second = fixture.view.test_project([60., 0., 0.]).unwrap();
            fixture.press(second, none);
            fixture.release(second, none);
        };

        // The same real focus loss already cancels a measurement in a drawable pane.
        let mut visible_blur = seeded();
        visible_blur.frame_in(
            [800., 600.],
            false,
            none,
            vec![egui::Event::WindowFocused(false)],
        );
        assert!(visible_blur.view.test_viewport_rect().is_some());
        assert!(!visible_blur.view.precision_measure.capturing());

        // A resize alone is not loss of focus; it must not discard the first point.
        let mut benign = seeded();
        let generation = benign.view.generation;
        benign.frame_in([1., 1.], true, none, vec![]);
        assert!(benign.view.test_viewport_rect().is_none());
        benign.frame(none, vec![]);
        assert_eq!(benign.view.generation, generation);
        click_second(&mut benign);
        assert_eq!(benign.view.precision_measure.captured_value(), Some(60.));

        // Do not clear a completed result on blur, whether the pane is visible or not.
        benign.frame_in(
            [1., 1.],
            false,
            none,
            vec![egui::Event::WindowFocused(false)],
        );
        assert!(benign.view.test_viewport_rect().is_none());
        benign.frame(none, vec![egui::Event::WindowFocused(true)]);
        assert_eq!(benign.view.generation, generation);
        assert_eq!(benign.view.precision_measure.captured_value(), Some(60.));

        let mut collapsed_blur = seeded();
        let generation = collapsed_blur.view.generation;
        collapsed_blur.frame_in(
            [1., 1.],
            false,
            none,
            vec![egui::Event::WindowFocused(false)],
        );
        assert!(collapsed_blur.view.test_viewport_rect().is_none());
        collapsed_blur.frame(none, vec![egui::Event::WindowFocused(true)]);
        assert!(collapsed_blur.view.test_viewport_rect().is_some());
        assert_eq!(collapsed_blur.view.generation, generation);
        let capture_survived = collapsed_blur.view.precision_measure.capturing();
        click_second(&mut collapsed_blur);
        assert_eq!(
            collapsed_blur.view.precision_measure.captured_value(),
            None,
            "a focus loss while collapsed left a stale measurement endpoint active on restore"
        );
        assert!(!capture_survived);

        // The cancellation doesn't disable subsequent deliberate measurements.
        collapsed_blur.view.precision_measure.begin_capture();
        let first = collapsed_blur.view.test_project([0., 0., 0.]).unwrap();
        collapsed_blur.press(first, none);
        collapsed_blur.release(first, none);
        click_second(&mut collapsed_blur);
        assert_eq!(
            collapsed_blur.view.precision_measure.captured_value(),
            Some(60.)
        );
    }

    impl BoxGestureFixture {
        fn new() -> Self {
            let items = vec![
                PreviewItem {
                    node_id: POINT_NODE,
                    tree: Tree::single(Value::Point([0., 0., 0.])),
                    selected: false,
                },
                PreviewItem {
                    node_id: CURVE_NODE,
                    tree: Tree::single(Value::Curve(Arc::new(Curve {
                        points: vec![[-60., 0., 0.], [60., 0., 0.]],
                        closed: false,
                        geometry: None,
                    }))),
                    selected: false,
                },
            ];
            let mut fixture = Self {
                ctx: egui::Context::default(),
                view: Viewport {
                    first_fit: false,
                    span: 220.,
                    ..Viewport::default()
                },
                items,
                point: Pos2::ZERO,
                picked: None,
                time: 0.0,
            };
            fixture.frame(egui::Modifiers::NONE, vec![]);
            fixture.point = fixture
                .view
                .test_project([0., 0., 0.])
                .unwrap_or_else(|| panic!("point is not projected"));
            fixture
        }

        fn frame(&mut self, modifiers: egui::Modifiers, events: Vec<egui::Event>) {
            self.frame_in([800., 600.], true, modifiers, events);
        }

        fn frame_in(
            &mut self,
            size: [f32; 2],
            focused: bool,
            modifiers: egui::Modifiers,
            events: Vec<egui::Event>,
        ) {
            self.time += 1.0 / 60.0;
            let _ = self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(size[0], size[1]))),
                    time: Some(self.time),
                    focused,
                    modifiers,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        self.picked = self.view.show(ui, &self.items);
                    });
                },
            );
        }

        fn drag(&mut self, start: Pos2, end: Pos2, modifiers: egui::Modifiers) {
            let end = end + Vec2::new(1., 1.);
            self.start_drag(start, end, modifiers);
            self.release(end, modifiers);
        }

        fn start_drag(&mut self, start: Pos2, end: Pos2, modifiers: egui::Modifiers) {
            self.press(start, modifiers);
            self.frame(modifiers, vec![egui::Event::PointerMoved(end)]);
        }

        fn press(&mut self, start: Pos2, modifiers: egui::Modifiers) {
            // Each gesture is a separate click, well past egui's 0.3 s double-click window.
            self.time += 1.0;
            self.frame(modifiers, vec![egui::Event::PointerMoved(start)]);
            self.frame(
                modifiers,
                vec![egui::Event::PointerButton {
                    pos: start,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers,
                }],
            );
        }

        fn release(&mut self, end: Pos2, modifiers: egui::Modifiers) {
            self.frame(
                modifiers,
                vec![egui::Event::PointerButton {
                    pos: end,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers,
                }],
            );
        }

        fn alt() -> egui::Modifiers {
            egui::Modifiers {
                alt: true,
                ..Default::default()
            }
        }

        fn shift() -> egui::Modifiers {
            egui::Modifiers {
                alt: true,
                shift: true,
                ..Default::default()
            }
        }

        fn ctrl() -> egui::Modifiers {
            egui::Modifiers {
                alt: true,
                ctrl: true,
                command: true,
                ..Default::default()
            }
        }

        /// A rectangle around the point, whose start corner is clear of the
        /// curve and which does not reach either curve endpoint.
        fn contains_rect(&self) -> (Pos2, Pos2) {
            (
                self.point + Vec2::new(-60., -40.),
                self.point + Vec2::new(20., 20.),
            )
        }

        fn intersects_rect(&self) -> (Pos2, Pos2) {
            (
                self.point + Vec2::new(20., -40.),
                self.point + Vec2::new(-60., 20.),
            )
        }
    }

    #[test]
    fn orientation_corner_click_changes_view_without_box_selection_or_rebuilding_scene() {
        let mut fixture = BoxGestureFixture::new();
        fixture.view.set_view("front");
        fixture.view.show_orientation_cube = true;
        let none = egui::Modifiers::NONE;
        fixture.frame(none, vec![]);
        let viewport = fixture.view.test_viewport_rect().unwrap();
        let area = orientation::region(viewport).unwrap();
        let corner = area.center() + Vec2::new(14., -14.);
        let generation = fixture.view.generation;
        fixture.press(corner, none);
        fixture.release(corner, none);
        assert!((fixture.view.yaw + FRAC_PI_4).abs() < 1e-12);
        assert!((fixture.view.pitch - (1_f64 / 2_f64.sqrt()).atan()).abs() < 1e-12);
        assert_eq!(fixture.view.generation, generation);
        assert!(fixture.view.take_box_selection().is_none());
        assert_eq!(
            orientation::region(fixture.view.test_viewport_rect().unwrap()),
            Some(area)
        );
    }

    #[test]
    fn orientation_cube_keeps_an_already_framed_long_model_in_view() {
        let mut fixture = BoxGestureFixture::new();
        let no = egui::Modifiers::NONE;
        let ends = [[0.0, -150.0, 0.0], [0.0, 150.0, 0.0]];
        fixture.items = vec![
            PreviewItem {
                node_id: POINT_NODE,
                tree: Tree::single(Value::Point([4.0, 0.0, 4.0])),
                selected: false,
            },
            PreviewItem {
                node_id: CURVE_NODE,
                tree: Tree::single(Value::Curve(Arc::new(Curve {
                    points: ends.to_vec(),
                    closed: false,
                    geometry: None,
                }))),
                selected: false,
            },
        ];
        fixture.view.set_view("front");
        fixture.view.show_orientation_cube = true;
        fixture.view.span = 24.0;
        fixture.view.target = [0.0; 3];
        fixture.frame(no, vec![]);
        let rect = fixture.view.test_viewport_rect().unwrap();
        let corner = orientation::region(rect).unwrap().center() + Vec2::new(14.0, -14.0);
        let generation = fixture.view.generation;
        assert!(fixture.view.framed_bounds().is_some(), "front view premise");
        assert!(
            ends.iter()
                .all(|&point| rect.contains(fixture.view.test_project(point).unwrap()))
        );

        fixture.press(corner, no);
        fixture.release(corner, no);
        assert!((fixture.view.yaw + FRAC_PI_4).abs() < 1e-12);
        assert!((fixture.view.pitch - (1_f64 / 2_f64.sqrt()).atan()).abs() < 1e-12);
        assert_eq!(fixture.view.generation, generation);
        assert_eq!(fixture.view.target, [0.0; 3]);
        assert!(fixture.picked.is_none());
        assert!(
            ends.iter()
                .all(|&point| rect.contains(fixture.view.test_project(point).unwrap())),
            "the orientation cube clipped an already-framed long model: span={}",
            fixture.view.span
        );
    }

    #[test]
    fn orientation_cube_does_not_refit_an_intentional_close_up() {
        let mut fixture = BoxGestureFixture::new();
        let no = egui::Modifiers::NONE;
        fixture.view.set_view("front");
        fixture.view.show_orientation_cube = true;
        fixture.view.span = 2.0;
        fixture.view.target = [1.0, 0.0, 0.5];
        fixture.frame(no, vec![]);
        assert!(fixture.view.framed_bounds().is_none(), "close-up premise");
        let rect = fixture.view.test_viewport_rect().unwrap();
        let corner = orientation::region(rect).unwrap().center() + Vec2::new(14.0, -14.0);
        let span = fixture.view.span.to_bits();
        let target = fixture.view.target.map(f64::to_bits);
        let generation = fixture.view.generation;

        fixture.press(corner, no);
        fixture.release(corner, no);
        assert!((fixture.view.yaw + FRAC_PI_4).abs() < 1e-12);
        assert!((fixture.view.pitch - (1_f64 / 2_f64.sqrt()).atan()).abs() < 1e-12);
        assert_eq!(fixture.view.span.to_bits(), span);
        assert_eq!(fixture.view.target.map(f64::to_bits), target);
        assert_eq!(fixture.view.generation, generation);
        assert!(fixture.picked.is_none());
    }

    #[test]
    fn embedded_orientation_cube_click_rotates_without_taking_keyboard_focus() {
        let ctx = egui::Context::default();
        let mut viewport = Viewport {
            first_fit: false,
            show_orientation_cube: true,
            span: 220.,
            ..Default::default()
        };
        viewport.set_view("front");
        let items = Arc::new(vec![PreviewItem {
            node_id: POINT_NODE,
            tree: Tree::single(Value::Point([0., 0., 0.])),
            selected: false,
        }]);
        let mut time = 0.0;
        let mut frame = |viewport: &mut Viewport, events| {
            time += 1. / 60.;
            let mut picked = None;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 600.))),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        picked = viewport.show_shared_owning_wheel(ui, &items);
                    });
                },
            );
            assert_eq!(picked, None);
        };
        frame(&mut viewport, vec![]);
        let area = orientation::region(viewport.test_viewport_rect().unwrap()).unwrap();
        let corner = area.center() + Vec2::new(14., -14.);
        let generation = viewport.generation;
        let pointer = |pressed| egui::Event::PointerButton {
            pos: corner,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut viewport, vec![egui::Event::PointerMoved(corner)]);
        frame(&mut viewport, vec![pointer(true)]);
        assert!((viewport.yaw + FRAC_PI_2).abs() < 1e-12);
        frame(&mut viewport, vec![pointer(false)]);
        let after_click = (viewport.yaw, viewport.pitch);
        assert!((after_click.0 + FRAC_PI_4).abs() < 1e-12);
        assert!((after_click.1 - (1_f64 / 2_f64.sqrt()).atan()).abs() < 1e-12);
        assert!(
            !ctx.wants_keyboard_input(),
            "the embedded cube stole keyboard focus"
        );
        frame(
            &mut viewport,
            vec![egui::Event::Key {
                key: egui::Key::ArrowLeft,
                physical_key: Some(egui::Key::ArrowLeft),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!((viewport.yaw, viewport.pitch), after_click);
        assert_eq!(viewport.generation, generation);
        assert_eq!(viewport.scene.points.len(), 1);
    }

    #[test]
    fn arrow_orbit_uses_three_step_sizes_and_declines_unrelated_modifiers() {
        assert_eq!(
            orbit_key_delta(egui::Key::ArrowLeft, egui::Modifiers::NONE),
            Some([15_f64.to_radians(), 0.])
        );
        assert_eq!(
            orbit_key_delta(egui::Key::ArrowUp, egui::Modifiers::SHIFT),
            Some([0., FRAC_PI_2])
        );
        assert_eq!(
            orbit_key_delta(egui::Key::ArrowRight, egui::Modifiers::CTRL),
            Some([-5_f64.to_radians(), 0.])
        );
        assert!(orbit_key_delta(egui::Key::ArrowDown, egui::Modifiers::ALT).is_none());
        assert!(orbit_key_delta(egui::Key::Tab, egui::Modifiers::NONE).is_none());
    }

    #[test]
    fn viewport_arrows_repeat_only_while_focused_and_enabled() {
        let mut fixture = BoxGestureFixture::new();
        let key = |key, repeat| egui::Event::Key {
            key,
            physical_key: Some(key),
            modifiers: egui::Modifiers::NONE,
            pressed: true,
            repeat,
        };
        let yaw = fixture.view.yaw;
        let none = egui::Modifiers::NONE;
        fixture.frame(none, vec![key(egui::Key::ArrowLeft, false)]);
        assert_eq!(fixture.view.yaw, yaw);
        fixture.press(fixture.point, none);
        fixture.release(fixture.point, none);
        fixture.frame(none, vec![]);
        fixture.frame(none, vec![key(egui::Key::ArrowLeft, false)]);
        fixture.frame(none, vec![key(egui::Key::ArrowLeft, true)]);
        assert!((fixture.view.yaw - yaw - 30_f64.to_radians()).abs() < 1e-12);
        fixture.view.keyboard_orbit_enabled = false;
        let modified = fixture.view.yaw;
        fixture.frame(none, vec![key(egui::Key::ArrowLeft, true)]);
        assert_eq!(fixture.view.yaw, modified);

        fixture.view.keyboard_orbit_enabled = true;
        let mut text = String::from("日本語");
        let _ = fixture.ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 600.))),
                events: vec![key(egui::Key::ArrowLeft, true)],
                ..Default::default()
            },
            |ctx| {
                egui::TopBottomPanel::top("other-panel").show(ctx, |ui| {
                    ui.text_edit_singleline(&mut text).request_focus();
                });
                egui::CentralPanel::default().show(ctx, |ui| {
                    fixture.view.show(ui, &fixture.items);
                });
            },
        );
        assert_eq!(fixture.view.yaw, modified);
    }

    #[test]
    fn left_to_right_contains_and_right_to_left_intersects() {
        let mut fixture = BoxGestureFixture::new();
        let (start, end) = fixture.contains_rect();
        fixture.drag(start, end, BoxGestureFixture::alt());
        let selection = fixture
            .view
            .take_box_selection()
            .unwrap_or_else(|| panic!("left-to-right box selection missing"));
        assert_eq!(selection.nodes, BTreeSet::from([POINT_NODE]));
        assert_eq!(selection.mode, BoxSelectMode::Replace);

        let (start, end) = fixture.intersects_rect();
        fixture.drag(start, end, BoxGestureFixture::alt());
        let selection = fixture
            .view
            .take_box_selection()
            .unwrap_or_else(|| panic!("right-to-left box selection missing"));
        assert_eq!(selection.nodes, BTreeSet::from([POINT_NODE, CURVE_NODE]));
        assert_eq!(selection.mode, BoxSelectMode::Replace);
    }

    #[test]
    fn shift_adds_and_ctrl_subtracts() {
        let mut fixture = BoxGestureFixture::new();
        let (start, end) = fixture.contains_rect();
        fixture.drag(start, end, BoxGestureFixture::shift());
        assert_eq!(
            fixture
                .view
                .take_box_selection()
                .map(|selection| selection.mode),
            Some(BoxSelectMode::Add)
        );
        let (start, end) = fixture.intersects_rect();
        fixture.drag(start, end, BoxGestureFixture::ctrl());
        assert_eq!(
            fixture
                .view
                .take_box_selection()
                .map(|selection| selection.mode),
            Some(BoxSelectMode::Subtract)
        );
    }

    #[test]
    fn plain_drag_still_orbits_and_does_not_box_select() {
        let mut fixture = BoxGestureFixture::new();
        let yaw = fixture.view.yaw;
        let (start, end) = fixture.contains_rect();
        fixture.drag(start, end, egui::Modifiers::NONE);
        assert!(fixture.view.take_box_selection().is_none());
        assert_ne!(fixture.view.yaw, yaw, "plain drag must still orbit");
    }

    #[test]
    fn alt_drag_while_stale_does_not_box_select() {
        let mut fixture = BoxGestureFixture::new();
        fixture.view.box_select_enabled = false;
        let (start, end) = fixture.contains_rect();
        fixture.drag(start, end, BoxGestureFixture::alt());
        assert!(fixture.view.take_box_selection().is_none());
    }

    #[test]
    fn box_select_cancels_when_preview_becomes_stale_mid_drag() {
        let mut fixture = BoxGestureFixture::new();
        let alt = BoxGestureFixture::alt();
        let (start, end) = fixture.contains_rect();
        fixture.start_drag(start, end, alt);
        fixture.view.box_select_enabled = false;
        fixture.frame(alt, vec![]);
        fixture.view.box_select_enabled = true;
        fixture.release(end, alt);

        assert!(fixture.view.take_box_selection().is_none());
    }

    #[test]
    fn box_select_cancels_when_projected_geometry_changes_mid_drag() {
        let mut fixture = BoxGestureFixture::new();
        let alt = BoxGestureFixture::alt();
        let (start, end) = fixture.contains_rect();
        fixture.start_drag(start, end, alt);
        fixture.items[0].tree = Tree::single(Value::Point([70., 0., 0.]));
        fixture.release(end, alt);

        assert!(fixture.view.take_box_selection().is_none());
    }

    #[test]
    fn fresh_coalesced_press_keeps_its_true_drag_origin() {
        let mut fixture = BoxGestureFixture::new();
        let (start, end) = fixture.contains_rect();
        let alt = BoxGestureFixture::alt();
        fixture.frame(alt, vec![egui::Event::PointerMoved(start)]);
        fixture.frame(
            alt,
            vec![
                egui::Event::PointerButton {
                    pos: start,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: alt,
                },
                egui::Event::PointerMoved(end),
            ],
        );
        // egui deliberately cannot resolve a click-and-drag widget as dragging
        // in the press frame, even if that batch already crossed the threshold.
        assert!(fixture.view.box_drag.is_none());
        assert_eq!(
            fixture.view.empty_box_press.map(|press| press.position),
            Some(start)
        );
        fixture.frame(alt, vec![egui::Event::PointerMoved(end + Vec2::splat(1.))]);
        assert_eq!(
            fixture.view.box_drag.as_ref().map(|drag| drag.start),
            Some(start)
        );
        fixture.release(end, alt);
        assert_eq!(
            fixture.view.take_box_selection().unwrap().nodes,
            BTreeSet::from([POINT_NODE])
        );
    }

    #[test]
    fn coalesced_focus_loss_clears_press_and_cancels_box_drag() {
        for already_dragging in [false, true] {
            let mut fixture = BoxGestureFixture::new();
            let (start, end) = fixture.contains_rect();
            let alt = BoxGestureFixture::alt();
            if already_dragging {
                fixture.start_drag(start, end, alt);
                assert!(fixture.view.box_drag.is_some());
            } else {
                fixture.press(start, alt);
                assert!(fixture.view.empty_box_press.is_some());
            }

            fixture.frame(
                alt,
                vec![
                    egui::Event::WindowFocused(false),
                    egui::Event::WindowFocused(true),
                    egui::Event::PointerMoved(end + Vec2::new(1., 1.)),
                ],
            );
            assert!(fixture.view.empty_box_press.is_none());
            if already_dragging {
                assert!(
                    fixture
                        .view
                        .box_drag
                        .as_ref()
                        .is_some_and(|drag| drag.cancelled)
                );
            } else {
                assert!(fixture.view.box_drag.is_none());
            }
            fixture.release(end, alt);
            assert!(fixture.view.take_box_selection().is_none());
        }
    }

    #[test]
    fn alt_press_on_a_point_keeps_camera_drag_after_scene_rebuild() {
        let mut fixture = BoxGestureFixture::new();
        let alt = BoxGestureFixture::alt();
        let start = fixture.point;
        let end = start + Vec2::new(35., 35.);
        assert_eq!(fixture.view.pick(start), Some(POINT_NODE));
        fixture.press(start, alt);
        assert!(fixture.view.box_drag.is_none());

        // Only the unrelated curve changes when movement crosses the threshold.
        fixture.items.remove(1);
        let yaw = fixture.view.yaw;
        fixture.frame(alt, vec![egui::Event::PointerMoved(end)]);
        assert!(fixture.view.box_drag.is_none());
        fixture.release(end, alt);
        assert!(fixture.view.take_box_selection().is_none());
        assert_ne!(fixture.view.yaw, yaw, "the press must remain a camera drag");
    }

    #[test]
    fn empty_press_is_not_reused_after_the_scene_rebuilds_before_drag() {
        let mut fixture = BoxGestureFixture::new();
        let alt = BoxGestureFixture::alt();
        let (start, end) = fixture.contains_rect();
        assert_eq!(fixture.view.pick(start), None);
        fixture.press(start, alt);
        assert!(fixture.view.empty_box_press.is_some());

        fixture.items.remove(1);
        fixture.frame(alt, vec![egui::Event::PointerMoved(end)]);
        assert!(fixture.view.box_drag.is_none());
        fixture.release(end, alt);
        assert!(fixture.view.take_box_selection().is_none());
    }

    #[test]
    fn stale_preview_between_press_and_threshold_invalidates_the_press() {
        let mut fixture = BoxGestureFixture::new();
        let alt = BoxGestureFixture::alt();
        let (start, end) = fixture.contains_rect();
        fixture.press(start, alt);
        assert!(fixture.view.empty_box_press.is_some());

        fixture.view.box_select_enabled = false;
        fixture.frame(alt, vec![]);
        fixture.view.box_select_enabled = true;
        fixture.frame(alt, vec![egui::Event::PointerMoved(end)]);
        assert!(fixture.view.box_drag.is_none());
        fixture.release(end, alt);
        assert!(fixture.view.take_box_selection().is_none());
    }

    #[test]
    fn box_select_ignores_points_omitted_by_the_preview_budget() {
        let mut fixture = BoxGestureFixture::new();
        // With MAX_POINTS + 1 points, the preview keeps the first MAX_POINTS.
        // The only point near the selection is the omitted final point.
        fixture.items = vec![
            PreviewItem {
                node_id: CURVE_NODE,
                tree: Tree {
                    branches: std::collections::BTreeMap::from([(
                        vec![0],
                        vec![Value::Point([80., 0., 0.]); MAX_POINTS],
                    )]),
                },
                selected: false,
            },
            PreviewItem {
                node_id: POINT_NODE,
                tree: Tree::single(Value::Point([0., 0., 0.])),
                selected: false,
            },
        ];
        fixture.frame(egui::Modifiers::NONE, vec![]);
        let (start, end) = fixture.contains_rect();
        fixture.drag(start, end, BoxGestureFixture::alt());

        let selection = fixture.view.take_box_selection().expect("finished drag");
        assert!(selection.nodes.is_empty(), "{:?}", selection.nodes);
    }

    #[test]
    fn box_select_uses_release_position_and_modifiers_before_later_input() {
        let mut fixture = BoxGestureFixture::new();
        let alt = BoxGestureFixture::alt();
        let (start, end) = fixture.contains_rect();
        let release = Pos2::new(fixture.point.x - 10., end.y);
        fixture.start_drag(start, end, alt);
        fixture.frame(
            egui::Modifiers::NONE,
            vec![
                egui::Event::PointerButton {
                    pos: release,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: BoxGestureFixture::shift(),
                },
                egui::Event::PointerMoved(end),
            ],
        );

        let selection = fixture.view.take_box_selection().expect("finished drag");
        assert_eq!(selection.mode, BoxSelectMode::Add);
        assert!(selection.nodes.is_empty(), "{:?}", selection.nodes);
    }

    #[test]
    fn box_select_does_not_extend_into_the_adjacent_panel() {
        let mut fixture = BoxGestureFixture::new();
        let rect = fixture
            .view
            .test_viewport_rect()
            .expect("viewport rectangle");
        let camera = fixture.view.camera(rect);
        let start = Pos2::new(rect.right() - 50., rect.center().y - 30.);
        let end = Pos2::new(rect.right() + 100., rect.center().y + 30.);
        let offscreen_x = rect.right() + 40.;
        let world = add(
            camera.target,
            mul(
                camera.right,
                f64::from(offscreen_x - camera.center.x) / camera.scale,
            ),
        );
        fixture.items = vec![PreviewItem {
            node_id: POINT_NODE,
            tree: Tree::single(Value::Point(world)),
            selected: false,
        }];
        fixture.frame(egui::Modifiers::NONE, vec![]);
        fixture.drag(start, end, BoxGestureFixture::alt());

        let selection = fixture.view.take_box_selection().expect("finished drag");
        assert!(selection.nodes.is_empty(), "{:?}", selection.nodes);
    }
}

#[cfg(test)]
mod rendering_tests {
    use super::*;

    #[test]
    fn oversized_display_warning_survives_a_narrow_high_dpi_pane() {
        for (dims, suffix) in [([200., 10., 10.], Some("X")), ([200., 200., 200.], None)] {
            let b = nodes::kernel_bridge::box_solid(dims[0], dims[1], dims[2], &|| false).unwrap();
            let mut v = Viewport {
                printer: Printer::BambuA1Mini,
                ..Default::default()
            };
            v.ensure_scene(&[PreviewItem {
                node_id: 1,
                tree: Tree::single(Value::Brep(Arc::new(b))),
                selected: false,
            }]);
            assert!(!v.bed_plan().unwrap().fits);
            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, crate::theme::Mode::Dark);
            let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(160., 94.));
            let mut r = egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            };
            r.viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(2.);
            let out = ctx.run(r, |c| {
                let painter = c
                    .layer_painter(egui::LayerId::background())
                    .with_clip_rect(rect);
                v.paint_print_info(&painter, rect, true, Color32::WHITE, Color32::GRAY);
            });
            let lines: Vec<_> = out
                .shapes
                .iter()
                .filter_map(|s| {
                    if let Shape::Text(t) = &s.shape {
                        Some(t.galley.text())
                    } else {
                        None
                    }
                })
                .collect();
            assert!(
                lines.iter().any(|s| s.contains("表示メッシュは台外")),
                "{lines:?}"
            );
            assert!(!lines.iter().any(|s| s.contains("は台内")));
            if let Some(expected) = suffix {
                assert!(
                    lines
                        .iter()
                        .any(|s| s.contains(&format!("台外: {expected}"))),
                    "{lines:?}"
                );
            }
        }
    }

    #[test]
    fn end_on_dimension_label_stays_readable_when_the_view_cube_is_enabled() {
        let solid = nodes::kernel_bridge::box_solid(40., 30., 12., &|| false).unwrap();
        let items = [PreviewItem {
            node_id: 1,
            tree: Tree::single(Value::Brep(Arc::new(solid))),
            selected: false,
        }];
        let mut view = Viewport {
            first_fit: false,
            dimension_axes: [false, false, true],
            show_orientation_cube: true,
            span: 100.,
            ..Default::default()
        };
        view.set_view("top");
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640., 480.))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    assert!(view.show(ui, &items).is_none());
                });
            },
        );
        let screen = view.test_viewport_rect().unwrap();
        let cube =
            orientation::region(screen).expect("the optional view cube has a visible region");
        let label = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Text(text) if text.galley.text() == "Z 12.0 mm" => {
                    Some(text.galley.mesh_bounds.translate(text.pos.to_vec2()))
                }
                _ => None,
            })
            .expect("the end-on Z axis must retain its original dimension label");
        assert!(screen.contains_rect(label));
        let collision = label.intersect(cube);
        assert!(
            collision.width() <= 0. || collision.height() <= 0.,
            "the view cube obscured the end-on Z dimension label: {label:?} over {cube:?}"
        );
    }

    #[test]
    fn out_of_bed_warning_beats_mass_when_only_one_line_fits() {
        let solid = nodes::kernel_bridge::box_solid(200., 10., 10., &|| false).unwrap();
        let mut v = Viewport {
            printer: Printer::BambuA1Mini,
            ..Default::default()
        };
        v.ensure_scene(&[PreviewItem {
            node_id: 1,
            tree: Tree::single(Value::Brep(Arc::new(solid))),
            selected: false,
        }]);
        assert!(!v.bed_plan().unwrap().fits);
        for (width, height, reduced) in [
            (160., 70., false),
            (160., 94., true),
            (320. / 3., 70., false),
            (320. / 3., 94., true),
        ] {
            v.scene.reduced = reduced;
            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, crate::theme::Mode::Dark);
            let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height));
            let mut input = egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(3.);
            let out = ctx.run(input, |c| {
                let painter = c
                    .layer_painter(egui::LayerId::background())
                    .with_clip_rect(rect);
                v.paint_print_info(&painter, rect, true, Color32::WHITE, Color32::GRAY);
            });
            let lines: Vec<_> = out
                .shapes
                .iter()
                .filter_map(|s| {
                    if let Shape::Text(t) = &s.shape {
                        assert!(
                            rect.contains_rect(t.galley.mesh_bounds.translate(t.pos.to_vec2()))
                        );
                        Some(t.galley.text())
                    } else {
                        None
                    }
                })
                .collect();
            assert!(
                lines.iter().any(|label| label.contains("台外")),
                "{width}x{height}: {lines:?}"
            );
            assert!(
                !lines
                    .iter()
                    .any(|label| label.contains("概算") || label.contains("台内")),
                "{lines:?}"
            );
        }
    }

    #[test]
    fn bed_report_does_not_measure_preview_values_outside_export() {
        let box_mesh = nodes::kernel_bridge::box_solid(10., 10., 10., &|| false).unwrap();
        let visible_only =
            nodes::surface_kernel::ClosedSolid::box_bounds([0.; 3], [300., 10., 10.]).unwrap();
        let input = [
            PreviewItem {
                node_id: 1,
                tree: Tree::single(Value::Brep(Arc::new(box_mesh))),
                selected: false,
            },
            PreviewItem {
                node_id: 2,
                tree: Tree::single(Value::Solid(Arc::new(visible_only))),
                selected: false,
            },
        ];
        let mut view = Viewport {
            printer: Printer::BambuA1Mini,
            ..Default::default()
        };
        view.ensure_scene(&input);
        let b = view.scene.bounds.unwrap();
        assert!(b.max[0] - b.min[0] >= 300.);
        assert_eq!(view.scene.report.as_ref().unwrap().skipped_values, 1);
        let ([xmin, _, _], [xmax, _, _]) = view.model_box().unwrap();
        assert!((xmax - xmin - 10.).abs() < 1e-7);
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(160., 170.));
        let mut raw = egui::RawInput {
            screen_rect: Some(rect),
            ..Default::default()
        };
        raw.viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(2.);
        let f = ctx.run(raw, |ctx| {
            let painter = ctx
                .layer_painter(egui::LayerId::background())
                .with_clip_rect(rect);
            view.paint_print_info(&painter, rect, true, Color32::WHITE, Color32::GRAY)
        });
        let seen: Vec<_> = f
            .shapes
            .iter()
            .filter_map(|s| {
                if let Shape::Text(t) = &s.shape {
                    Some(t.galley.text())
                } else {
                    None
                }
            })
            .collect();
        assert!(
            seen.iter()
                .any(|s| s.contains("計測対象外あり") || s.contains("表示中に計測対象外"))
        );
        assert!(
            seen.iter().any(|s| s.contains("表示メッシュ寸法は台内")),
            "{seen:?}"
        );
        assert!(
            !seen
                .iter()
                .any(|s| s.contains("全体") || s.contains("印刷可能"))
        );
    }

    #[test]
    fn real_overlapping_boxes_show_mesh_estimate_without_print_approval() {
        let go = || false;
        let a = nodes::kernel_bridge::box_solid(10., 10., 10., &go).unwrap();
        let b = nodes::kernel_bridge::translate(&a, [5., 0., 0.], &go).unwrap();
        let inputs = [
            PreviewItem {
                node_id: 1,
                tree: Tree::single(Value::Brep(Arc::new(a))),
                selected: false,
            },
            PreviewItem {
                node_id: 2,
                tree: Tree::single(Value::Brep(Arc::new(b))),
                selected: false,
            },
        ];
        let mut view = Viewport {
            printer: Printer::BambuA1,
            ..Default::default()
        };
        view.ensure_scene(&inputs);
        let r = view.scene.report.as_ref().unwrap();
        assert!(r.is_closed());
        assert!((r.signed_volume_mm3.abs() - 2000.).abs() < 1e-8);
        // These bodies overlap by 500 mm³. The preview aggregate is not material union.
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(160., 160.));
        let mut raw = egui::RawInput {
            screen_rect: Some(rect),
            ..Default::default()
        };
        raw.viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(2.);
        let f = ctx.run(raw, |ctx| {
            let p = ctx
                .layer_painter(egui::LayerId::background())
                .with_clip_rect(rect);
            view.paint_print_info(&p, rect, true, Color32::WHITE, Color32::GRAY);
        });
        let texts: Vec<_> = f
            .shapes
            .iter()
            .filter_map(|s| {
                if let Shape::Text(t) = &s.shape {
                    Some(t.galley.text())
                } else {
                    None
                }
            })
            .collect();
        assert!(
            texts.iter().any(|s| s.contains("メッシュ概算 2.00 cm³")),
            "{texts:?}"
        );
        assert!(
            texts.iter().any(|s| s.contains("印刷可否は未判定")),
            "{texts:?}"
        );
        assert!(
            texts.iter().any(|s| s.contains("表示メッシュ寸法は台内")),
            "{texts:?}"
        );
        assert!(
            !texts
                .iter()
                .any(|s| s.contains("印刷可能") || s.contains("に収まります"))
        );
    }

    #[test]
    fn print_volume_label_fits_clip_and_never_invents_closed_volume() {
        for dpi in [1.5, 2.0] {
            for (width, clip_width) in [
                (400.0, 400.0),
                (320.0 / dpi, 320.0 / dpi),
                (400.0, 320.0 / dpi),
            ] {
                for (h, open, vol) in [
                    (48., false, 1000.),
                    (92., false, 1000.),
                    (160., false, 1.0e13),
                    (160., true, 1000.),
                ] {
                    let mut view = Viewport::default();
                    view.scene.report = Some(ExportReport {
                        bounds: Some([[0.; 3], [10.; 3]]),
                        triangles: 12,
                        open_edges: usize::from(open),
                        signed_volume_mm3: vol,
                        ..Default::default()
                    });
                    let ctx = egui::Context::default();
                    crate::theme::configure(&ctx, crate::theme::Mode::Dark);
                    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, h));
                    let clip = Rect::from_min_size(Pos2::ZERO, Vec2::new(clip_width, h));
                    let mut raw = egui::RawInput {
                        screen_rect: Some(rect),
                        ..Default::default()
                    };
                    raw.viewports
                        .get_mut(&egui::ViewportId::ROOT)
                        .unwrap()
                        .native_pixels_per_point = Some(dpi);
                    let output = ctx.run(raw, |ctx| {
                        assert_eq!(ctx.pixels_per_point(), dpi);
                        let painter = ctx
                            .layer_painter(egui::LayerId::background())
                            .with_clip_rect(clip);
                        view.paint_print_info(&painter, rect, true, Color32::WHITE, Color32::GRAY)
                    });
                    let mut text = Vec::new();
                    for clipped in &output.shapes {
                        if let Shape::Text(t) = &clipped.shape {
                            let ink = t.visual_bounding_rect();
                            assert!(clip.contains_rect(ink), "{dpi},{clip_width},{h}: {ink:?}");
                            assert!(ink.max.y <= h - 24.0);
                            text.push(t.galley.text());
                        }
                    }
                    if h == 48. {
                        assert!(text.is_empty());
                    } else if open {
                        assert!(text.iter().any(|s| s.contains("体積・重量は未判定")));
                        assert!(!text.iter().any(|s| s.contains("cm³")));
                    } else {
                        assert!(
                            text.iter().any(|s| s.contains("メッシュ")
                                && s.contains("概算")
                                && s.contains("cm³")),
                            "{dpi},{clip_width},{h}: {text:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn axis_overlay_camera_basis_and_label_bounds() {
        let rect = Rect::from_min_size(Pos2::new(18.0, 27.0), Vec2::new(250.0, 160.0));
        let mut view = Viewport::default();
        // Real camera state: axial, opposite, oblique and near-polar views.
        for orthographic in [false, true] {
            view.orthographic = orthographic;
            for yaw_step in 0..72 {
                view.yaw = f64::from(yaw_step) * TAU / 72.0;
                for pitch_step in -18..=18 {
                    view.pitch = f64::from(pitch_step) * FRAC_PI_2 / 18.0;
                    let camera = view.camera(rect);
                    let overlay = axis_overlay_layout(rect, camera).unwrap();
                    let repeat = axis_overlay_layout(rect, camera).unwrap();
                    for (i, mark) in overlay.marks.iter().enumerate() {
                        let mut world_axis = camera.target;
                        world_axis[i] += 1.0;
                        let projected = camera.project(world_axis) - camera.project(camera.target);
                        let delta = mark.end - overlay.origin;
                        // Perspective may change magnitude, never screen direction.
                        if delta.length() > 0.01 {
                            assert!(delta.normalized().dot(projected.normalized()) > 0.999);
                        }
                        assert!((delta.x - camera.right[i] as f32 * AXIS_RAY_LENGTH).abs() < 0.001);
                        assert!((delta.y + camera.up[i] as f32 * AXIS_RAY_LENGTH).abs() < 0.001);
                        assert_eq!(mark.label, repeat.marks[i].label);
                        let bounds = axis_label_rect(mark.label);
                        assert!(rect.contains(bounds.min) && rect.contains(bounds.max));
                        assert!(
                            mark.label.distance(overlay.origin) + bounds.size().length() * 0.5
                                <= AXIS_OVERLAY_RADIUS
                        );
                        // The label backing must not cover any projected axis tip.
                        assert!(
                            mark.label.distance(overlay.origin) - bounds.size().length() * 0.5
                                > AXIS_RAY_LENGTH + 2.8
                        );
                        for previous in &overlay.marks[..i] {
                            assert!(!bounds.intersects(axis_label_rect(previous.label)));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn axis_overlay_end_on_and_overlap_are_distinct() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let mut view = Viewport {
            pitch: 0.0,
            ..Viewport::default()
        };
        for (yaw, sign) in [(0.0, 1.0), (PI, -1.0)] {
            view.yaw = yaw;
            let overlay = axis_overlay_layout(rect, view.camera(rect)).unwrap();
            assert!(overlay.marks[0].end_on);
            assert!((overlay.marks[0].depth - sign).abs() < 1e-10);
            assert!(!overlay.marks[1].end_on && !overlay.marks[2].end_on);
            assert!(overlay.marks[0].end.distance(overlay.origin) < 0.001);
        }
        view.yaw = -FRAC_PI_4;
        let overlay = axis_overlay_layout(rect, view.camera(rect)).unwrap();
        assert!(overlay.marks[0].end.distance(overlay.marks[1].end) < 0.001);
        assert!(overlay.marks[0].label.distance(overlay.marks[1].label) >= AXIS_LABEL_SEPARATION);
        assert!(
            axis_overlay_layout(
                Rect::from_min_size(Pos2::ZERO, Vec2::new(249.0, 160.0)),
                view.camera(rect)
            )
            .is_none()
        );
        assert!(
            axis_overlay_layout(
                Rect::from_min_size(Pos2::ZERO, Vec2::new(250.0, 159.0)),
                view.camera(rect)
            )
            .is_none()
        );
    }

    #[test]
    fn axis_overlay_ignores_pan_zoom_and_projection_mode() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let mut view = Viewport::default();
        let original = axis_overlay_layout(rect, view.camera(rect)).unwrap();
        view.target = [123.0, -456.0, 789.0];
        view.span = 1.0;
        view.orthographic = !view.orthographic;
        let changed = axis_overlay_layout(rect, view.camera(rect)).unwrap();
        for (before, after) in original.marks.iter().zip(&changed.marks) {
            assert_eq!(before.end, after.end);
            assert_eq!(before.label, after.label);
            assert_eq!(before.end_on, after.end_on);
        }
    }

    #[test]
    fn axis_overlay_palette_has_text_contrast_on_opaque_backing() {
        fn luminance(color: Color32) -> f64 {
            let linear = |channel: u8| {
                let value = f64::from(channel) / 255.0;
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
        }
        for dark in [false, true] {
            let (background, colors) = axis_overlay_palette(dark);
            assert_eq!(background.a(), 255);
            for color in colors {
                assert_eq!(color.a(), 255);
                let a = luminance(background);
                let b = luminance(color);
                assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5);
            }
        }
    }

    #[test]
    fn axis_overlay_painter_emits_three_separated_visible_labels() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(250.0, 160.0));
        let mut view = Viewport {
            pitch: 0.0,
            ..Viewport::default()
        };
        let ctx = egui::Context::default();
        fn collect(shape: &Shape, clip: Rect, labels: &mut Vec<(String, Rect)>) {
            match shape {
                Shape::Text(text) => {
                    let label = text.galley.text();
                    if matches!(label, "X" | "Y" | "Z") {
                        let bounds = text.visual_bounding_rect();
                        assert!(clip.contains(bounds.min) && clip.contains(bounds.max));
                        labels.push((label.to_owned(), bounds));
                    }
                }
                Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, clip, labels);
                    }
                }
                _ => {}
            }
        }
        for dark in [false, true] {
            for yaw in [0.0, -FRAC_PI_4, PI] {
                view.yaw = yaw;
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(rect),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            view.paint_axes(&ui.painter_at(rect), rect, view.camera(rect), dark);
                        });
                    },
                );
                let mut labels = Vec::new();
                for shape in &output.shapes {
                    collect(&shape.shape, shape.clip_rect, &mut labels);
                }
                labels.sort_by(|a, b| a.0.cmp(&b.0));
                let layout = axis_overlay_layout(rect, view.camera(rect)).unwrap();
                for ((_, bounds), mark) in labels.iter().zip(&layout.marks) {
                    let chip = axis_label_rect(mark.label);
                    assert!(chip.contains(bounds.min) && chip.contains(bounds.max));
                }
                assert_eq!(
                    labels
                        .iter()
                        .map(|(label, _)| label.as_str())
                        .collect::<Vec<_>>(),
                    ["X", "Y", "Z"]
                );
                for (i, (_, bounds)) in labels.iter().enumerate() {
                    assert!(rect.contains(bounds.min) && rect.contains(bounds.max));
                    for (_, other) in &labels[..i] {
                        assert!(!bounds.intersects(*other));
                    }
                }
            }
        }
    }

    fn render_input(
        view: &mut Viewport,
        frame_modifiers: egui::Modifiers,
        wheel_or_pinch: egui::Event,
    ) {
        let ctx = egui::Context::default();
        for events in [
            vec![egui::Event::PointerMoved(Pos2::new(200., 220.))],
            vec![wheel_or_pinch],
        ] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 600.))),
                    modifiers: frame_modifiers,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        view.show_previous(ui);
                    });
                },
            );
        }
    }

    fn render_wheel(view: &mut Viewport, modifiers: egui::Modifiers, scroll: f32) {
        render_input(
            view,
            modifiers,
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0., scroll),
                modifiers,
            },
        );
    }

    fn ctrl_modifier() -> egui::Modifiers {
        egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        }
    }

    fn viewport_point_click(
        tail: impl FnOnce(Pos2, Pos2) -> Vec<egui::Event>,
        click: u64,
    ) -> Option<u64> {
        let ctx = egui::Context::default();
        let mut v = Viewport::default();
        v.set_view("top");
        let items = Arc::new(vec![
            PreviewItem {
                node_id: 17,
                tree: Tree::single(Value::Point([-30., 0., 0.])),
                selected: false,
            },
            PreviewItem {
                node_id: 29,
                tree: Tree::single(Value::Point([30., 0., 0.])),
                selected: false,
            },
        ]);
        let frame = |v: &mut Viewport, events: Vec<egui::Event>| {
            let mut selected = None;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(720., 460.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        selected = v.show_shared(ui, &items);
                    });
                },
            );
            selected
        };
        frame(&mut v, vec![]);
        frame(&mut v, vec![]);
        let points = &v.projected.as_ref().unwrap().points;
        let start = points.iter().find(|p| p.node_id == click).unwrap().p;
        let other = points.iter().find(|p| p.node_id != click).unwrap().p;
        assert!(start.distance(other) > 20.);
        let button = |pressed| egui::Event::PointerButton {
            pos: start,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut v, vec![egui::Event::PointerMoved(start)]);
        frame(&mut v, vec![button(true)]);
        let mut events = vec![button(false)];
        events.extend(tail(start, other));
        frame(&mut v, events)
    }

    #[test]
    fn viewport_selects_clicked_node_not_another_point_under_queued_motion() {
        assert_eq!(
            viewport_point_click(|_, other| vec![egui::Event::PointerMoved(other)], 17),
            Some(17)
        );
    }

    #[test]
    fn viewport_click_before_pointer_moves_into_blank_space_is_not_lost() {
        assert_eq!(
            viewport_point_click(
                |_, other| vec![egui::Event::PointerMoved(other + Vec2::new(0., 60.))],
                29
            ),
            Some(29)
        );
    }

    #[test]
    fn viewport_unbatched_point_click_still_selects_normally() {
        assert_eq!(viewport_point_click(|_, _| Vec::new(), 29), Some(29));
    }

    #[test]
    fn viewport_ambiguous_batch_does_not_use_a_later_nonclick_release() {
        let selected = viewport_point_click(
            |start, other| {
                let button = |pos, pressed| egui::Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                // The first release qualifies as a click. A second primary gesture
                // moves too far to be a click, and then the pointer returns to start.
                vec![
                    button(start, true),
                    egui::Event::PointerMoved(other),
                    button(other, false),
                    egui::Event::PointerMoved(start),
                ]
            },
            17,
        );
        assert_eq!(
            selected,
            Some(17),
            "ambiguous releases must use egui's existing pick fallback"
        );
    }

    #[test]
    fn viewport_ctrl_horizontal_wheel_does_not_zoom() {
        let mut view = Viewport::default();
        let original = (view.span, view.target);
        let ctrl = ctrl_modifier();
        render_input(
            &mut view,
            ctrl,
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: Vec2::new(1., 0.),
                modifiers: ctrl,
            },
        );
        assert_eq!((view.span, view.target), original);
    }

    #[test]
    fn viewport_ctrl_vertical_wheel_survives_modifiers_clearing_in_same_frame() {
        let mut view = Viewport::default();
        let original = (view.span, view.target);
        render_input(
            &mut view,
            egui::Modifiers::NONE,
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: Vec2::new(0., 1.),
                modifiers: ctrl_modifier(),
            },
        );
        assert!(view.span < original.0);
        assert_eq!(view.target, original.1);
    }

    #[test]
    fn viewport_explicit_pinch_is_not_treated_as_a_modified_wheel() {
        for modifiers in [egui::Modifiers::NONE, ctrl_modifier()] {
            let mut view = Viewport::default();
            let original = (view.span, view.target);
            render_input(&mut view, modifiers, egui::Event::Zoom(1.15));
            assert_eq!((view.span, view.target), original);
        }
    }

    struct BedGridFixture {
        ctx: egui::Context,
        viewport: Viewport,
        items: Vec<PreviewItem>,
        project: persistence::Project,
        saved: Vec<u8>,
        /// The 3D view's area on the last frame, below the controls.
        view_rect: Rect,
    }

    impl BedGridFixture {
        fn new() -> Self {
            use nodes::model::{Graph, NodeKind};
            let mut graph = Graph::default();
            let id = graph.add(NodeKind::Point, [50., 40.]).unwrap();
            let node = graph.node_mut(id).unwrap();
            for (key, value) in [("x", 12.), ("y", 20.), ("z", 8.)] {
                node.params.insert(key.into(), value);
            }
            let saved =
                serde_json::to_vec(&persistence::Project::new("Bed grid test", graph)).unwrap();
            let project = persistence::decode_project(&saved).unwrap();
            let node = project.graph.node(id).unwrap();
            let point = ["x", "y", "z"].map(|key| node.params[key]);
            let items = vec![PreviewItem {
                node_id: id,
                tree: Tree::single(Value::Point(point)),
                selected: true,
            }];
            let viewport = Viewport {
                first_fit: false,
                span: 300.,
                ..Viewport::default()
            };
            Self {
                ctx: egui::Context::default(),
                viewport,
                items,
                project,
                saved,
                view_rect: Rect::NOTHING,
            }
        }
        fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            let mut view_rect = Rect::NOTHING;
            let output = self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(730., 560.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        self.viewport.controls(ui);
                        view_rect = ui.available_rect_before_wrap();
                        self.viewport.show(ui, &self.items);
                    });
                },
            );
            self.view_rect = view_rect;
            output
        }
        fn click(&mut self, caption: &str) {
            fn label(s: &Shape, clip: Rect, caption: &str) -> Option<Pos2> {
                match s {
                    Shape::Text(t) if t.galley.text() == caption => {
                        let pos = t.visual_bounding_rect().center();
                        clip.contains(pos).then_some(pos)
                    }
                    Shape::Vec(shapes) => shapes.iter().find_map(|s| label(s, clip, caption)),
                    _ => None,
                }
            }
            self.frame(vec![]);
            let output = self.frame(vec![]);
            let pos = output
                .shapes
                .iter()
                .find_map(|s| label(&s.shape, s.clip_rect, caption))
                .unwrap_or_else(|| panic!("{caption:?} not visible"));
            self.frame(vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                self.frame(vec![egui::Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }]);
            }
            self.frame(vec![]);
        }
        fn floor_lines(&self) -> usize {
            self.viewport
                .projected
                .as_ref()
                .unwrap()
                .under
                .iter()
                .filter(|s| matches!(s, Shape::LineSegment { .. }))
                .count()
        }
        fn volume_lines(&self) -> usize {
            self.viewport
                .projected
                .as_ref()
                .unwrap()
                .over
                .iter()
                .filter(|s| matches!(s, Shape::LineSegment { .. }))
                .count()
        }
    }

    #[test]
    fn live_hover_label_waits_and_hides_before_drag_or_on_stale_preview() {
        fn count(shape: &Shape) -> usize {
            match shape {
                Shape::Text(text) if text.galley.text() == "点" => 1,
                Shape::Vec(shapes) => shapes.iter().map(count).sum(),
                _ => 0,
            }
        }
        let BedGridFixture {
            ctx,
            mut viewport,
            items,
            ..
        } = BedGridFixture::new();
        let frame = |viewport: &mut Viewport, time, events, live: bool| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(730., 560.))),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        // Use an explicit setting: unrelated app instances
                        // can load a saved "off" option during this test run.
                        viewport.show_snapshot(ui, live.then_some(items.as_slice()), false, true);
                    });
                },
            )
            .shapes
            .iter()
            .map(|s| count(&s.shape))
            .sum::<usize>()
        };
        assert_eq!(frame(&mut viewport, 0., vec![], true), 0);
        let projected = viewport
            .projected
            .as_ref()
            .expect("first viewport projection");
        assert_eq!(projected.points.len(), 1);
        let point = projected.points[0].p;
        assert_eq!(
            frame(
                &mut viewport,
                0.10,
                vec![egui::Event::PointerMoved(point)],
                true
            ),
            0
        );
        assert_eq!(frame(&mut viewport, 0.18, vec![], true), 0);
        let since = viewport
            .hover
            .0
            .as_ref()
            .expect("settled point hover")
            .since;
        assert_eq!(frame(&mut viewport, since + 0.20, vec![], true), 0);
        assert_eq!(frame(&mut viewport, since + 0.37, vec![], true), 1);
        let button = |pressed| egui::Event::PointerButton {
            pos: point,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        assert_eq!(frame(&mut viewport, 0.57, vec![button(true)], true), 0);
        assert_eq!(frame(&mut viewport, 0.58, vec![button(false)], true), 0);
        assert_eq!(frame(&mut viewport, 0.62, vec![], true), 0);
        assert_eq!(frame(&mut viewport, 1.01, vec![], true), 1);
        assert_eq!(frame(&mut viewport, 1.02, vec![], false), 0);
        assert_eq!(frame(&mut viewport, 1.03, vec![], true), 0);
    }

    #[test]
    fn grid_toggle_hides_only_bed_ruling_after_choosing_a_printer() {
        let mut f = BedGridFixture::new();
        f.click("なし");
        f.click("Bambu A1");
        assert_eq!(f.viewport.printer, Printer::BambuA1);
        let ruled_lines = f.floor_lines();
        let volume_lines = f.volume_lines();
        assert!(ruled_lines > 4);
        assert_eq!(volume_lines, 8);
        f.click("グリッド");
        assert!(!f.viewport.show_grid);
        assert_eq!(f.floor_lines(), 4, "off should keep just the plate outline");
        assert_eq!(
            f.volume_lines(),
            volume_lines,
            "printer volume stays visible"
        );
        assert_eq!(
            f.viewport.projected.as_ref().unwrap().points.len(),
            1,
            "model remains visible"
        );
        f.click("グリッド");
        assert_eq!(
            f.floor_lines(),
            ruled_lines,
            "turning Grid back on restores its ruling"
        );
        assert_eq!(
            serde_json::to_vec(&f.project).unwrap(),
            f.saved,
            "viewport options must not rewrite the saved graph"
        );
    }

    #[test]
    fn grid_toggle_still_controls_world_ruling_without_a_printer() {
        let mut f = BedGridFixture::new();
        f.frame(vec![]);
        assert!(f.floor_lines() > 4);
        f.click("グリッド");
        assert_eq!(f.floor_lines(), 0);
        assert_eq!(f.volume_lines(), 0);
        f.click("グリッド");
        assert!(f.floor_lines() > 4);
    }

    #[test]
    fn viewport_grid_and_orientation_controls_are_independent() {
        // Count only labels drawn inside the 3D view: the dimension-guide
        // controls above it also have "X"/"Y"/"Z" checkbox captions.
        fn axis_labels(shape: &Shape, view: Rect) -> usize {
            match shape {
                Shape::Text(text)
                    if matches!(text.galley.text(), "X" | "Y" | "Z")
                        && view.contains(text.visual_bounding_rect().center()) =>
                {
                    1
                }
                Shape::Vec(shapes) => shapes.iter().map(|s| axis_labels(s, view)).sum(),
                _ => 0,
            }
        }

        let mut f = BedGridFixture::new();
        for printer in [Printer::Off, Printer::BambuA1] {
            f.viewport.printer = printer;
            f.frame(vec![]);
            let initial = f.frame(vec![]);
            let labels = |output: &egui::FullOutput, view: Rect| {
                output
                    .shapes
                    .iter()
                    .map(|s| axis_labels(&s.shape, view))
                    .sum::<usize>()
            };
            assert_eq!(labels(&initial, f.view_rect), 3);
            let fresh_labels = |f: &mut BedGridFixture| {
                let output = f.frame(vec![]);
                labels(&output, f.view_rect)
            };
            let floor = f.floor_lines();
            let volume = f.volume_lines();
            let generation = f.viewport.generation;
            let geometry = f.viewport.geometry_hash;
            let selection = f.viewport.selection_hash;
            let world = &f.viewport.scene.points[0];
            let world_point = (world.p, world.node_id, world.selected);
            let projection = f.viewport.projected.as_ref().unwrap();
            let hash = projection.hash;
            let screen_point = projection.points[0].p;
            let camera = (
                f.viewport.yaw,
                f.viewport.pitch,
                f.viewport.target,
                f.viewport.span,
            );
            assert_eq!(f.viewport.pick(screen_point), Some(world_point.1));

            f.click("XYZ方向軸");
            assert!(!f.viewport.show_orientation_axes);
            assert_eq!(fresh_labels(&mut f), 0);
            assert_eq!(f.floor_lines(), floor);
            assert_eq!(f.volume_lines(), volume);
            assert_eq!(f.viewport.projected.as_ref().unwrap().hash, hash);

            f.click("グリッド");
            assert!(!f.viewport.show_grid);
            assert_eq!(fresh_labels(&mut f), 0);
            assert_eq!(f.floor_lines(), if printer == Printer::Off { 0 } else { 4 });
            assert_eq!(f.volume_lines(), volume);

            f.click("XYZ方向軸");
            assert!(f.viewport.show_orientation_axes);
            assert_eq!(fresh_labels(&mut f), 3);
            assert!(!f.viewport.show_grid);
            f.click("グリッド");
            assert!(f.viewport.show_grid);
            assert_eq!(f.floor_lines(), floor);
            assert_eq!(f.volume_lines(), volume);
            assert_eq!(f.viewport.generation, generation);
            assert_eq!(f.viewport.geometry_hash, geometry);
            assert_eq!(f.viewport.selection_hash, selection);
            let world = &f.viewport.scene.points[0];
            assert_eq!((world.p, world.node_id, world.selected), world_point);
            assert_eq!(
                (
                    f.viewport.yaw,
                    f.viewport.pitch,
                    f.viewport.target,
                    f.viewport.span,
                ),
                camera
            );
            assert_eq!(
                f.viewport.projected.as_ref().unwrap().points[0].p,
                screen_point
            );
            assert_eq!(f.viewport.pick(screen_point), Some(world_point.1));
            assert_eq!(serde_json::to_vec(&f.project).unwrap(), f.saved);
        }
    }

    #[test]
    fn floor_axes_toggle_preserves_ruling_and_printer_outline() {
        let mut f = BedGridFixture::new();
        f.frame(vec![]);
        let floor = f.floor_lines();
        let generation = f.viewport.generation;
        let geometry = f.viewport.geometry_hash;
        let selection = f.viewport.selection_hash;
        let point = f.viewport.projected.as_ref().unwrap().points[0].p;
        assert!(f.viewport.show_floor_axes);
        assert!(floor > 2);

        f.click("床XY軸");
        assert!(!f.viewport.show_floor_axes);
        assert_eq!(f.floor_lines(), floor - 2);
        assert!(f.viewport.show_grid);
        assert!(f.viewport.show_orientation_axes);
        f.click("グリッド");
        assert_eq!(f.floor_lines(), 0);
        f.click("グリッド");
        assert_eq!(f.floor_lines(), floor - 2);

        f.viewport.printer = Printer::BambuA1;
        f.frame(vec![]);
        let bed = f.floor_lines();
        let volume = f.volume_lines();
        f.click("床XY軸");
        assert!(
            !f.viewport.show_floor_axes,
            "printer has no world XY axis setting"
        );
        assert_eq!(f.floor_lines(), bed);
        assert_eq!(f.volume_lines(), volume);

        f.viewport.printer = Printer::Off;
        f.frame(vec![]);
        assert_eq!(f.floor_lines(), floor - 2);
        f.click("床XY軸");
        assert!(f.viewport.show_floor_axes);
        assert_eq!(f.floor_lines(), floor);
        assert_eq!(f.viewport.generation, generation);
        assert_eq!(f.viewport.geometry_hash, geometry);
        assert_eq!(f.viewport.selection_hash, selection);
        assert_eq!(f.viewport.projected.as_ref().unwrap().points[0].p, point);
        assert_eq!(serde_json::to_vec(&f.project).unwrap(), f.saved);
    }

    #[test]
    fn viewport_ctrl_wheel_zooms_without_moving_target() {
        let mut view = Viewport::default();
        let before = view.target;
        let span = view.span;
        render_wheel(
            &mut view,
            egui::Modifiers {
                ctrl: true,
                command: true,
                ..Default::default()
            },
            6.,
        );
        assert!(view.span < span);
        assert_eq!(view.target, before);
    }

    #[test]
    fn viewport_plain_wheel_keeps_off_center_cursor_anchor() {
        let mut view = Viewport::default();
        let before = view.target;
        let span = view.span;
        render_wheel(&mut view, egui::Modifiers::NONE, 6.);
        assert!(view.span < span);
        assert_ne!(view.target, before);
    }

    struct PerspectiveFitTest {
        ctx: egui::Context,
        view: Viewport,
        items: Vec<PreviewItem>,
        points: Vec<V3>,
    }

    impl PerspectiveFitTest {
        fn new(points: Vec<V3>) -> Self {
            let mut view = Viewport::default();
            view.set_view("front");
            view.show_grid = false;
            let tree = Tree {
                branches: [(vec![0], points.iter().copied().map(Value::Point).collect())].into(),
            };
            Self {
                ctx: egui::Context::default(),
                view,
                items: vec![PreviewItem {
                    node_id: 1,
                    tree,
                    selected: false,
                }],
                points,
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(430., 580.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        self.view.controls(ui);
                        self.view.show(ui, &self.items);
                    });
                },
            )
        }

        fn click(&mut self, label: &str) {
            fn find(shape: &Shape, label: &str) -> Option<Pos2> {
                match shape {
                    Shape::Text(t) if t.galley.text() == label => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, label)),
                    _ => None,
                }
            }
            let output = self.frame(vec![]);
            let pos = output
                .shapes
                .iter()
                .find_map(|shape| find(&shape.shape, label))
                .expect("viewport control must be drawn");
            self.frame(vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                self.frame(vec![egui::Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }]);
            }
        }

        fn assert_visible(&self) {
            let rect = self.view.projected.as_ref().unwrap().rect;
            let cam = self.view.camera(rect);
            for &world in &self.points {
                let pos = cam.project(world);
                assert!(
                    rect.shrink(8.).contains(pos),
                    "{world:?} projected to {pos:?} outside {rect:?}"
                );
            }
        }
    }

    #[test]
    fn submillimeter_model_fills_view_on_first_fit_and_fit_button() {
        for orthographic in [true, false] {
            let points = vec![[-0.0005, -0.0009, -0.0002], [0.0005, 0.0009, 0.0002]];
            let mut test = PerspectiveFitTest::new(points);
            test.view.orthographic = orthographic;
            test.frame(vec![]);

            let assert_framed = |test: &PerspectiveFitTest| {
                test.assert_visible();
                let a = test.view.test_project(test.points[0]).unwrap();
                let b = test.view.test_project(test.points[1]).unwrap();
                assert!(
                    a.distance(b) > 100.0,
                    "submillimeter geometry remained too small: {a:?}, {b:?}"
                );
            };
            assert_framed(&test);

            let rect = test.view.test_viewport_rect().unwrap();
            test.view.zoom_by(rect, 0.1, None);
            test.click("全体");
            assert_framed(&test);
        }
    }

    #[test]
    fn named_views_round_trip_independent_cameras_and_projections() {
        let mut view = Viewport::default();
        view.set_view("front");
        view.target = [2.0, 3.0, 4.0];
        view.span = 12.0;
        let front = NamedCamera::capture(&view);
        view.named_views.input = "正面".into();
        view.named_views.register(front).unwrap();

        view.set_view("iso");
        view.orthographic = false;
        view.target = [-20.0, 8.0, 3.0];
        view.span = 80.0;
        let iso = NamedCamera::capture(&view);
        view.named_views.input = "斜め".into();
        view.named_views.register(iso).unwrap();

        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, 400.0));
        let expected = view.camera(rect).project([7.0, 1.0, 4.0]);
        for (index, saved) in [front, iso].into_iter().enumerate() {
            view.named_views.selected = Some(index);
            let recalled = view.named_views.recall().unwrap();
            view.auto_rotate = true;
            view.first_fit = true;
            view.fit_requested = true;
            view.restore_named_camera(recalled);
            assert_eq!(NamedCamera::capture(&view), saved);
            assert_eq!(view.camera(rect).perspective, !saved.orthographic);
            assert!(!view.auto_rotate && !view.first_fit && !view.fit_requested);
            assert!(view.projected.is_none());
        }
        assert_eq!(view.camera(rect).project([7.0, 1.0, 4.0]), expected);
        assert_eq!(view.named_views.entries.len(), 2);
    }

    #[test]
    fn named_views_validate_names_update_rename_delete_transactionally() {
        let mut views = NamedViews::default();
        let camera = NamedCamera::capture(&Viewport::default());
        for invalid in ["", "  ", "bad\nname"] {
            views.input = invalid.into();
            assert!(views.register(camera).is_err());
        }
        views.input = "a".repeat(MAX_VIEW_NAME_CHARS + 1);
        assert!(views.register(camera).is_err());
        views.input = "  正面  ".into();
        views.register(camera).unwrap();
        views.input = "正面".into();
        assert!(views.register(camera).is_err());

        let other = NamedCamera {
            orthographic: false,
            span: 20.0,
            ..camera
        };
        views.input = "斜め".into();
        views.register(other).unwrap();
        views.input = "正面".into();
        assert!(views.rename().is_err());
        views.input = "作業用".into();
        views.rename().unwrap();
        assert_eq!(views.entries[1], (String::from("作業用"), other));
        let invalid = NamedCamera {
            span: f64::NAN,
            ..camera
        };
        assert!(views.update(invalid).is_err());
        assert_eq!(views.recall(), Some(other));

        views.update(camera).unwrap();
        assert_eq!(views.entries[0], (String::from("正面"), camera));
        assert_eq!(views.recall(), Some(camera));
        views.delete().unwrap();
        assert_eq!(views.entries.len(), 1);
        assert!(views.recall().is_none());
        assert!(views.delete().is_err());
        assert!(views.update(other).is_err());
        assert!(views.rename().is_err());
    }

    #[test]
    fn named_views_are_bounded_and_not_part_of_project_persistence() {
        let mut view = Viewport::default();
        let project = persistence::Project::new("test", nodes::model::Graph::default());
        let bytes = serde_json::to_vec(&project).unwrap();
        let camera = NamedCamera::capture(&view);
        for index in 0..MAX_NAMED_VIEWS {
            view.named_views.input = format!("ビュー{index}");
            view.named_views.register(camera).unwrap();
        }
        view.named_views.input = "上限超過".into();
        assert!(view.named_views.register(camera).is_err());
        assert_eq!(view.named_views.entries.len(), MAX_NAMED_VIEWS);
        // Evaluation clearing is not document replacement.
        view.clear();
        assert_eq!(view.named_views.entries.len(), MAX_NAMED_VIEWS);
        assert_eq!(serde_json::to_vec(&project).unwrap(), bytes);
        // App::perform and recovery replace the viewport with its default.
        view = Viewport::default();
        assert!(view.named_views.entries.is_empty());
        assert!(view.named_views.recall().is_none());
    }

    #[test]
    fn named_views_toolbar_register_recall_update_and_delete() {
        let mut test = BedGridFixture::new();
        test.click("名前付きビュー");
        // Allow the collapsible body to finish its opening animation.
        for _ in 0..20 {
            test.frame(vec![]);
        }
        test.click("ビュー名");
        test.frame(vec![egui::Event::Text("正面".into())]);
        assert_eq!(test.viewport.named_views.input, "正面");
        let first = NamedCamera::capture(&test.viewport);
        test.click("登録");
        assert_eq!(test.viewport.named_views.recall(), Some(first));

        test.viewport.orthographic = false;
        test.viewport.span = 80.0;
        let second = NamedCamera::capture(&test.viewport);
        test.click("ビュー名");
        test.frame(vec![egui::Event::Text("詳細".into())]);
        assert_eq!(test.viewport.named_views.input, "詳細");
        test.click("登録");
        assert_eq!(test.viewport.named_views.entries.len(), 2);
        test.viewport.span = 40.0;
        let updated = NamedCamera::capture(&test.viewport);
        test.click("更新");
        assert_eq!(test.viewport.named_views.recall(), Some(updated));
        test.viewport.orthographic = true;
        test.viewport.span = 300.0;
        test.click("呼び出し");
        assert_eq!(NamedCamera::capture(&test.viewport), updated);
        assert_ne!(first, second);
        assert_eq!(test.viewport.named_views.entries[0].1, first);
        test.click("削除");
        assert_eq!(test.viewport.named_views.entries.len(), 1);
        assert!(test.viewport.named_views.recall().is_none());
        assert_eq!(NamedCamera::capture(&test.viewport), updated);

        test.click("ビューを選択");
        test.click("正面（正投影）");
        test.click("呼び出し");
        assert_eq!(NamedCamera::capture(&test.viewport), first);
    }

    #[test]
    fn fitting_a_single_point_retains_a_useful_scale() {
        let point = [2.0, -3.0, 4.0];
        for orthographic in [true, false] {
            let mut test = PerspectiveFitTest::new(vec![point]);
            test.view.orthographic = orthographic;
            test.frame(vec![]);
            test.assert_visible();
            assert_eq!(test.view.target, point);
            assert_eq!(test.view.span, ZERO_EXTENT_FIT_SPAN);
        }
    }

    #[test]
    fn perspective_fit_toolbar_frames_a_deep_model() {
        let points = Bounds {
            min: [-45., -1200., -35.],
            max: [45., 1200., 35.],
        }
        .corners()
        .to_vec();
        let mut test = PerspectiveFitTest::new(points);
        test.frame(vec![]);
        test.assert_visible(); // Orthographic fit and toolbar start unchanged.
        test.click("正投影");
        assert!(!test.view.orthographic);
        test.click("全体");
        test.assert_visible();
    }

    #[test]
    fn initial_perspective_fit_keeps_camera_in_front_of_an_axial_model() {
        let mut test = PerspectiveFitTest::new(vec![[0., -1200., 0.], [0., 1200., 0.]]);
        test.view.orthographic = false;
        test.frame(vec![]);
        let rect = test.view.projected.as_ref().unwrap().rect;
        let camera = test.view.camera(rect);
        let min_depth = test
            .points
            .iter()
            .map(|&p| camera.distance - camera.depth(p))
            .fold(f64::INFINITY, f64::min);
        assert!(
            min_depth > 0.,
            "the eye is inside the model depth range: {min_depth}"
        );
        test.assert_visible();
    }

    fn camera(perspective: bool) -> Camera {
        Camera {
            right: [1.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            eye: [0.0, 0.0, 1.0],
            target: [0.0; 3],
            scale: 1.0,
            center: Pos2::new(50.0, 50.0),
            perspective,
            distance: 100.0,
        }
    }

    fn triangle(camera: Camera, depths: [f64; 3], node_id: u64) -> WorldTriangle {
        let screen = [[10.0, 10.0], [90.0, 10.0], [10.0, 90.0]];
        let p = std::array::from_fn(|i| {
            let z = depths[i];
            let scale = camera.scale_at([0.0, 0.0, z]);
            [
                (screen[i][0] - f64::from(camera.center.x)) / scale,
                (f64::from(camera.center.y) - screen[i][1]) / scale,
                z,
            ]
        });
        WorldTriangle {
            p,
            normals: [[0.0, 0.0, 1.0]; 3],
            face: [0.0, 0.0, 1.0],
            plate: false,
            node_id,
            selected: node_id == 1,
        }
    }

    fn block_culling_fixture(count: usize) -> Viewport {
        let mut view = Viewport {
            show_grid: false,
            ..Viewport::default()
        };
        for i in 0..count {
            let offscreen = (i / TRIANGLE_BLOCK_SIZE) % 10 != 1;
            let x = if offscreen {
                10_000.0
            } else {
                (i % 30) as f64 - 15.0
            };
            let y = (i % 29) as f64 - 14.0;
            let z = (i % 3) as f64;
            let size = if i % 2 == 0 { 0.25 } else { 2.0 };
            view.scene.triangles.push(WorldTriangle {
                p: [[x, y, z], [x + size, y, z], [x, y + size, z]],
                normals: [[0.0, 0.0, 1.0]; 3],
                face: [0.0, 0.0, 1.0],
                plate: false,
                node_id: i as u64,
                selected: i % 7 == 0,
            });
        }
        view
    }

    #[test]
    fn block_culling_preserves_projection_pixels_and_owners() {
        let mut view = block_culling_fixture(LOD_MIN_TRIANGLES + 1);
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 100.0));
        for perspective in [false, true] {
            let camera = camera(perspective);
            for wireframe in [false, true] {
                view.wireframe = wireframe;
                view.scene.triangle_blocks.clear();
                let baseline = view.project(camera, rect, 1.0, true, 0);
                view.scene.rebuild_triangle_blocks();
                assert!(view.scene.triangle_blocks[0].offscreen(camera, rect));
                assert!(!view.scene.triangle_blocks[1].offscreen(camera, rect));
                let candidate = view.project(camera, rect, 1.0, true, 0);
                assert_eq!(
                    baseline.image.as_ref().map(|image| &image.pixels),
                    candidate.image.as_ref().map(|image| &image.pixels)
                );
                assert_eq!(baseline.raster_owners, candidate.raster_owners);
                assert_eq!(baseline.raster_nodes, candidate.raster_nodes);
                assert_eq!(baseline.under, candidate.under);
                assert_eq!(baseline.over, candidate.over);
                assert_eq!(
                    baseline
                        .triangles
                        .iter()
                        .map(|t| (t.node_id, t.p))
                        .collect::<Vec<_>>(),
                    candidate
                        .triangles
                        .iter()
                        .map(|t| (t.node_id, t.p))
                        .collect::<Vec<_>>()
                );
            }
        }
    }

    #[test]
    fn empty_depth_pass_keeps_background_unpickable_and_recovers() {
        let mut view = block_culling_fixture(64);
        view.scene.rebuild_triangle_blocks();
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 100.0));
        let mut camera = camera(false);
        let empty = view.project(camera, rect, 1.0, true, 0);
        assert!(empty.raster);
        assert_eq!(empty.raster_size, [100, 100]);
        assert!(empty.image.is_none());
        assert!(empty.raster_owners.is_empty());
        assert!(empty.raster_nodes.is_empty());
        view.projected = Some(empty);
        assert_eq!(view.pick(rect.center()), None);

        camera.target[0] = 10_000.0;
        let visible = view.project(camera, rect, 1.0, true, 1);
        assert!(visible.image.is_some());
        assert!(!visible.raster_nodes.is_empty());
        assert!(visible.raster_owners.iter().any(|&owner| owner != 0));
        view.projected = Some(visible);

        camera.target[0] = 0.0;
        view.projected = Some(view.project(camera, rect, 1.0, true, 2));
        assert!(view.projected.as_ref().unwrap().image.is_none());
        assert_eq!(view.pick(rect.center()), None);
    }

    #[test]
    fn block_bounds_keep_visible_edges_and_clamped_perspective() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 100.0));
        for perspective in [false, true] {
            let camera = camera(perspective);
            // The interval crosses both the view edge and the perspective clamp.
            let bounds = Bounds {
                min: [-1.0, -2.0, 90.0],
                max: [1000.0, 2.0, 110.0],
            };
            assert!(rect.contains(camera.project([0.0, 0.0, 100.0])));
            assert!(!bounds.offscreen(camera, rect));
            let outside = Bounds {
                min: [10_000.0, -2.0, 90.0],
                max: [11_000.0, 2.0, 110.0],
            };
            assert!(outside.offscreen(camera, rect));
            let boundary = Bounds::point([-50.0, 0.0, 0.0]);
            assert!(rect.contains(camera.project(boundary.min)));
            assert!(!boundary.offscreen(camera, rect));
        }
    }

    #[test]
    #[ignore = "manual CPU projection timing; not a presentation FPS measurement"]
    fn viewport_culling_frame_benchmark() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let mut camera = camera(false);
        camera.center = rect.center();
        for count in [10_000, 100_000, 200_000] {
            let mut view = block_culling_fixture(count);
            let mut times = [Vec::new(), Vec::new()];
            for repeat in 0..9 {
                // Alternate order to reduce warm-up/thermal bias.
                for mode in [repeat % 2, 1 - repeat % 2] {
                    if mode == 0 {
                        view.scene.triangle_blocks.clear();
                    } else {
                        view.scene.rebuild_triangle_blocks();
                    }
                    let start = std::time::Instant::now();
                    std::hint::black_box(view.project(camera, rect, 1.0, true, 0));
                    let ms = start.elapsed().as_secs_f64() * 1000.0;
                    if repeat != 0 {
                        times[mode].push(ms);
                    }
                }
            }
            for (mode, samples) in times.iter_mut().enumerate() {
                samples.sort_by(f64::total_cmp);
                let median = (samples[3] + samples[4]) * 0.5;
                println!(
                    "triangles={count} cached_blocks={} cpu_project_p50_ms={median:.3} cpu_project_max_ms={:.3} cpu_only_upper_bound_fps={:.1}",
                    mode == 1,
                    samples[7],
                    1000.0 / median
                );
            }
        }
    }

    #[test]
    fn lighting_changes_projection_colors_without_rebuilding_geometry_or_picking() {
        use nodes::lighting::{LightMode, LightingSettings};

        let camera = camera(false);
        let mut viewport = Viewport {
            show_grid: false,
            ..Default::default()
        };
        viewport.scene.triangles = vec![triangle(camera, [25.0; 3], 2)];
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 100.0));
        let old_hash = viewport.projection_hash(rect, true, 1.0);
        let before = viewport.project(camera, rect, 1.0, true, old_hash);
        let settings = LightingSettings {
            mode: LightMode::Directional,
            elevation_deg: 90.0,
            color_srgb: [255, 0, 0],
            ..Default::default()
        };
        viewport.lighting.apply(settings).unwrap();
        let new_hash = viewport.projection_hash(rect, true, 1.0);
        assert_ne!(old_hash, new_hash);
        let after = viewport.project(camera, rect, 1.0, true, new_hash);
        assert_eq!(before.raster_owners, after.raster_owners);
        assert_eq!(before.raster_nodes, after.raster_nodes);
        let image = after.image.as_ref().unwrap();
        let pixel = image.pixels[20 * image.size[0] + 20];
        assert!(pixel.r() > pixel.b());
        assert_ne!(before.image.as_ref().unwrap().pixels, image.pixels);
        assert_eq!(viewport.scene.triangles.len(), 1);
        assert_eq!(viewport.generation, 0);

        // The fallback triangle painter uses exactly the same lighting colors.
        viewport.accurate_depth = false;
        let painter = viewport.project(camera, rect, 1.0, true, new_hash);
        let mesh = painter
            .under
            .iter()
            .find_map(|shape| match shape {
                Shape::Mesh(mesh) => Some(mesh),
                _ => None,
            })
            .unwrap();
        assert!(mesh.vertices.iter().all(|v| v.color.r() > v.color.b()));
        assert_eq!(painter.triangles[0].node_id, 2);

        // Diagnostic colors are not affected by the lighting panel.
        viewport.accurate_depth = true;
        viewport.scene.triangles[0].selected = true;
        let selected = viewport.project(camera, rect, 1.0, true, new_hash);
        viewport
            .lighting
            .apply(LightingSettings::default())
            .unwrap();
        let legacy = viewport.project(camera, rect, 1.0, true, old_hash);
        assert_eq!(selected.image.unwrap().pixels, legacy.image.unwrap().pixels);
        viewport.scene.triangles[0].selected = false;
        let restored = viewport.project(camera, rect, 1.0, true, old_hash);
        assert_eq!(before.image.unwrap().pixels, restored.image.unwrap().pixels);
    }

    #[test]
    fn intersecting_surfaces_pick_the_rendered_front_face() {
        for perspective in [false, true] {
            let camera = camera(perspective);
            let mut viewport = Viewport::default();
            // Same screen triangle, but the slanted face crosses the flat
            // face. Its average world depth is always farther away.
            viewport.scene.triangles = vec![
                triangle(camera, [60.0, 0.0, 0.0], 1),
                triangle(camera, [25.0; 3], 2),
            ];
            let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 100.0));
            for scale in [0.73, 1.0, 1.375] {
                viewport.projected = Some(viewport.project(camera, rect, scale, true, 0));
                let projection = viewport.projected.as_ref().unwrap();
                let image = projection.image.as_ref().unwrap();
                for (point, expected) in [(Pos2::new(15.0, 15.0), 1), (Pos2::new(75.0, 15.0), 2)] {
                    let p = raster_position(rect, projection.raster_size, point);
                    let index = p.y.floor() as usize * image.size[0] + p.x.floor() as usize;
                    let pixel = image.pixels[index];
                    assert_eq!(pixel.a(), 255);
                    // Selected face is green-dominant; unselected is blue-dominant.
                    assert_eq!(pixel.g() > pixel.b(), expected == 1);
                    assert_eq!(viewport.pick(point), Some(expected));
                }
                assert_eq!(viewport.pick(Pos2::new(95.0, 95.0)), None);
            }

            // Fallback painter displays the flat face last at both locations.
            viewport.accurate_depth = false;
            viewport.projected = Some(viewport.project(camera, rect, 1.0, true, 0));
            assert_eq!(viewport.pick(Pos2::new(15.0, 15.0)), Some(2));
        }
    }

    #[test]
    fn raster_never_exceeds_the_texture_side_limit() {
        // A tall side panel at 2× once produced a 648×2313 depth image,
        // which egui rejects with a panic for sides above 2048.
        for (w, h, ppp) in [
            (324.0, 1156.5, 2.0),
            (1156.5, 324.0, 2.0),
            (400.0, 6000.0, 1.0),
            (10_000_000.0, 0.1, 1.0),
            (3000.0, 20.0, 1.0),
        ] {
            let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h));
            let [width, height] = raster_dimensions(rect, raster_scale(rect, ppp));
            assert!(width > 0 && height > 0, "{w}×{h} at {ppp}");
            assert!(
                width <= MAX_RASTER_SIDE && height <= MAX_RASTER_SIDE,
                "{w}×{h} at {ppp}: {width}×{height}"
            );
            assert!(width * height <= MAX_RASTER_PIXELS);
        }
    }

    #[test]
    fn raster_preserves_normal_dimensions_and_respects_the_pixel_budget() {
        let size = |w, h, ppp| {
            let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h));
            raster_dimensions(rect, raster_scale(rect, ppp))
        };
        assert_eq!(size(1200.0, 720.0, 1.0), [1200, 720]);
        assert_eq!(size(100.0, 100.0, 1.375), [138, 138]);
        for (w, h, ppp) in [
            (1200.0, 720.0, 2.0),
            (5000.0, 1600.0, 1.0),
            (7600.0, 2000.0, 1.5),
            (2000.0, 7600.0, 1.5),
            (10_000_000.0, 0.1, 1.0),
        ] {
            let [width, height] = size(w, h, ppp);
            assert!(width > 0 && height > 0);
            assert!(
                width * height <= MAX_RASTER_PIXELS,
                "{w}×{h} at {ppp}: {width}×{height}"
            );
        }
    }

    #[test]
    fn reduced_raster_keeps_rendered_depth_and_picking_in_sync() {
        let camera = camera(false);
        let mut viewport = Viewport::default();
        viewport.scene.triangles = vec![
            triangle(camera, [60.0, 0.0, 0.0], 1),
            triangle(camera, [25.0; 3], 2),
        ];
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(7600.0, 2000.0));
        viewport.projected = Some(viewport.project(camera, rect, raster_scale(rect, 1.5), true, 0));
        let projection = viewport.projected.as_ref().unwrap();
        let image = projection.image.as_ref().unwrap();
        assert_eq!(projection.raster_size, image.size);
        assert!(image.size[0] * image.size[1] <= MAX_RASTER_PIXELS);
        for (point, expected) in [(Pos2::new(15.0, 15.0), 1), (Pos2::new(75.0, 15.0), 2)] {
            let p = raster_position(rect, projection.raster_size, point);
            let pixel = image.pixels[p.y.floor() as usize * image.size[0] + p.x.floor() as usize];
            assert_eq!(pixel.a(), 255);
            assert_eq!(pixel.g() > pixel.b(), expected == 1);
            assert_eq!(viewport.pick(point), Some(expected));
        }
        assert_eq!(viewport.pick(Pos2::new(95.0, 95.0)), None);
    }

    #[test]
    fn raster_pick_handles_zero_node_id_background_and_equal_depth() {
        let camera = camera(false);
        let mut viewport = Viewport::default();
        viewport.scene.triangles = vec![
            triangle(camera, [25.0; 3], 0),
            triangle(camera, [25.0; 3], 42),
        ];
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 100.0));
        viewport.projected = Some(viewport.project(camera, rect, 1.375, true, 0));
        let projection = viewport.projected.as_ref().unwrap();
        assert!(projection.triangles.is_empty());
        assert_eq!(projection.raster_nodes, [0, 42]);
        assert_eq!(viewport.pick(Pos2::new(20.0, 20.0)), Some(0));
        assert_eq!(viewport.pick(Pos2::new(95.0, 95.0)), None);
        assert_eq!(viewport.pick(Pos2::new(101.0, 20.0)), None);
    }

    #[test]
    fn pick_memo_is_discarded_with_the_projection() {
        let camera = camera(false);
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 100.0));
        let at = Pos2::new(50.0, 50.0);
        let mut viewport = Viewport::default();
        viewport.scene.points.push(WorldPoint {
            p: [0.0; 3],
            node_id: 11,
            selected: false,
        });
        viewport.projected = Some(viewport.project(camera, rect, 1.0, true, 1));
        assert_eq!(viewport.pick(at), Some(11));
        assert_eq!(viewport.pick(at), Some(11));
        assert_eq!(
            viewport.projected.as_ref().unwrap().last_pick.get(),
            Some((at, Some((11, ElementKind::Point))))
        );
        viewport.scene.points[0].node_id = 22;
        viewport.projected = Some(viewport.project(camera, rect, 1.0, true, 2));
        assert_eq!(viewport.projected.as_ref().unwrap().last_pick.get(), None);
        assert_eq!(viewport.pick(at), Some(22));
        viewport.scene.points.clear();
        viewport.projected = Some(viewport.project(camera, rect, 1.0, true, 3));
        assert_eq!(viewport.pick(at), None);
        assert_eq!(
            viewport.projected.as_ref().unwrap().last_pick.get(),
            Some((at, None))
        );
    }

    #[test]
    fn visible_overlays_take_priority_over_surfaces_in_paint_order() {
        let camera = camera(false);
        let mut viewport = Viewport::default();
        viewport
            .scene
            .triangles
            .push(triangle(camera, [25.0; 3], 1));
        viewport.scene.segments.push(WorldSegment {
            a: [-40.0, 30.0, -50.0],
            b: [30.0, 30.0, -50.0],
            node_id: 2,
            selected: false,
            color: None,
        });
        viewport.scene.points.push(WorldPoint {
            p: [-30.0, 30.0, -80.0],
            node_id: 3,
            selected: false,
        });
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 100.0));
        viewport.projected = Some(viewport.project(camera, rect, 1.0, true, 0));
        assert_eq!(viewport.pick(Pos2::new(20.0, 20.0)), Some(3));
        assert_eq!(viewport.pick(Pos2::new(40.0, 20.0)), Some(2));
        assert_eq!(viewport.pick(Pos2::new(40.0, 40.0)), Some(1));
        // The same hits name what is under the pointer, for the hover label (#675).
        assert_eq!(
            viewport.element_at(Pos2::new(20.0, 20.0)),
            Some((3, ElementKind::Point))
        );
        assert_eq!(
            viewport.element_at(Pos2::new(40.0, 20.0)),
            Some((2, ElementKind::Curve))
        );
        assert_eq!(
            viewport.element_at(Pos2::new(40.0, 40.0)),
            Some((1, ElementKind::Face))
        );
    }
}

#[cfg(test)]
mod display_sampling_tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn report_does_not_keep_the_old_box_beyond_the_viewport_sampling_limit() {
        let go = || false;
        let small = Arc::new(nodes::kernel_bridge::box_solid(10., 10., 10., &go).unwrap());
        let big = Arc::new(nodes::kernel_bridge::box_solid(20., 20., 20., &go).unwrap());
        let preview = |body| {
            let mut items = (1..=4)
                .map(|node_id| PreviewItem {
                    node_id,
                    selected: false,
                    tree: Tree {
                        branches: BTreeMap::from([(
                            vec![0],
                            vec![Value::Number(0.); MAX_VALUES / 4],
                        )]),
                    },
                })
                .collect::<Vec<_>>();
            items.push(PreviewItem {
                node_id: 5,
                selected: false,
                tree: Tree {
                    branches: BTreeMap::from([(vec![0], vec![Value::Brep(body)])]),
                },
            });
            Arc::new(items)
        };
        let old_items = preview(small);
        let new_items = preview(big);
        let direct = persistence::mesh_stats_refs(new_items.iter().map(|i| &i.tree)).unwrap();
        assert_eq!(direct.mesh_count, 1);
        assert_eq!(direct.skipped_values, MAX_VALUES);
        assert!((direct.signed_volume_mm3 - 8000.).abs() < 1e-6);
        let ctx = egui::Context::default();
        let draw = |view: &mut Viewport, items: &Arc<Vec<PreviewItem>>| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 600.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = view.show_shared(ui, items);
                    });
                },
            );
        };
        let mut view = Viewport::default();
        draw(&mut view, &old_items);
        assert!(view.scene.reduced && view.scene.triangles.is_empty());
        let old = view.scene.report.as_ref().unwrap();
        assert!((old.signed_volume_mm3 - 1000.).abs() < 1e-6);
        let mut fresh = Viewport::default();
        draw(&mut fresh, &new_items);
        assert!(fresh.scene.reduced && fresh.scene.triangles.is_empty());
        let expected = fresh.scene.report.as_ref().unwrap();
        assert!((expected.signed_volume_mm3 - 8000.).abs() < 1e-6);
        assert_eq!(expected.bounds, direct.bounds);

        let scenes = view.cache_work.scene_builds;
        let audits = view.cache_work.diagnostic_attempts;
        draw(&mut view, &new_items);
        assert!(view.scene.reduced && view.scene.triangles.is_empty());
        assert_eq!(
            view.cache_work.scene_builds, scenes,
            "no change may enter the sampled render scene"
        );
        let actual = view.scene.report.as_ref().unwrap();
        assert_eq!(
            actual.bounds, expected.bounds,
            "report kept stale dimensions for an undrawn tail"
        );
        assert!((actual.signed_volume_mm3 - expected.signed_volume_mm3).abs() < 1e-6);
        assert_eq!(view.cache_work.diagnostic_attempts, audits + 1);
        draw(&mut view, &new_items);
        // A distinct immutable packet can reuse the same mesh handle.
        let same_report = Arc::new(
            new_items
                .iter()
                .map(|item| PreviewItem {
                    node_id: item.node_id,
                    tree: item.tree.clone(),
                    selected: item.selected,
                })
                .collect(),
        );
        draw(&mut view, &same_report);
        assert_eq!(view.cache_work.diagnostic_attempts, audits + 1);
        assert_eq!(view.cache_work.scene_builds, scenes);

        // When a configured printer's bed moves or its fit changes, the
        // report-only update must also invalidate the drawn bed.
        let oversized = nodes::kernel_bridge::box_solid(200., 10., 10., &go).unwrap();
        let oversized = nodes::kernel_bridge::translate(&oversized, [40., -2., 3.], &go).unwrap();
        let offset_items = preview(Arc::new(oversized));
        let mut with_printer = Viewport {
            printer: Printer::BambuA1Mini,
            ..Default::default()
        };
        draw(&mut with_printer, &old_items);
        assert!(with_printer.bed_plan().unwrap().fits);
        let prior_drawing = format!("{:?}", with_printer.projected.as_ref().unwrap().under);
        let prior_scenes = with_printer.cache_work.scene_builds;
        draw(&mut with_printer, &offset_items);
        let plan = with_printer.bed_plan().unwrap();
        assert_eq!((plan.center, plan.ground), ([40., -2.], 3.));
        assert!(!plan.fits && plan.exceeding == [true, false, false]);
        assert_eq!(with_printer.cache_work.scene_builds, prior_scenes);
        let new_drawing = format!("{:?}", with_printer.projected.as_ref().unwrap().under);
        assert!(
            new_drawing != prior_drawing,
            "cached printer-bed drawing ignores changed report bounds"
        );
    }

    #[test]
    fn thin_evenly_keeps_order_and_spans_the_whole_list() {
        let short: Vec<usize> = (0..5).collect();
        assert_eq!(thin_evenly(short.clone(), 5), short);
        let kept = thin_evenly((0..20_000).collect::<Vec<usize>>(), MAX_POINTS);
        assert_eq!(kept.len(), MAX_POINTS);
        assert_eq!(kept.first(), Some(&0));
        assert!(kept.windows(2).all(|pair| pair[0] < pair[1]));
        // The last kept sample sits in the final stride, not in the first 6000 values.
        assert!(*kept.last().unwrap_or(&0) >= 19_990);
    }

    #[test]
    fn reduced_preview_still_warns_when_one_coordinate_is_excluded() {
        let mut points: Vec<Value> = (0..=MAX_POINTS)
            .map(|i| Value::Point([i as f64, 0.0, 0.0]))
            .collect();
        points.push(Value::Point([MAX_COORDINATE + 1.0, 0.0, 0.0]));
        let mut viewport = Viewport::default();
        let items = Arc::new(vec![PreviewItem {
            node_id: 1,
            tree: Tree {
                branches: BTreeMap::from([(vec![0], points)]),
            },
            selected: false,
        }]);
        let ctx = egui::Context::default();
        let mut frame = || {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 600.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = viewport.show_shared(ui, &items);
                    });
                },
            )
        };
        let _ = frame();
        let output = frame();

        assert!(viewport.scene.reduced);
        assert_eq!(viewport.scene.invalid, 1);
        assert_eq!(viewport.scene.points.len(), MAX_POINTS);
        fn visible_warning(shape: &Shape, clip: Rect) -> bool {
            match shape {
                Shape::Text(text) => {
                    text.galley.text() == "簡略表示中・表示できない面や座標あり"
                        && clip.contains(text.visual_bounding_rect().center())
                }
                Shape::Vec(shapes) => shapes.iter().any(|shape| visible_warning(shape, clip)),
                _ => false,
            }
        }
        assert!(
            output
                .shapes
                .iter()
                .any(|shape| visible_warning(&shape.shape, shape.clip_rect)),
            "the combined warning did not reach the viewport painter"
        );
    }

    #[test]
    fn large_point_lists_are_thinned_across_their_length() {
        let points: Vec<Value> = (0..20_000)
            .map(|i| Value::Point([f64::from(i), 0.0, 0.0]))
            .collect();
        let mut branches = BTreeMap::new();
        branches.insert(vec![0], points);
        let items = [PreviewItem {
            node_id: 1,
            tree: Tree { branches },
            selected: false,
        }];
        let mut viewport = Viewport::default();
        viewport.ensure_scene(&items);
        assert!(viewport.scene.reduced);
        assert_eq!(viewport.scene.points.len(), MAX_POINTS);
        let last_x = viewport.scene.points.last().map(|point| point.p[0]);
        assert!(last_x.is_some_and(|x| x >= 19_990.0));
    }
}

#[cfg(test)]
mod lod_tests {
    use super::*;

    fn face(p: [V3; 3], node_id: u64) -> WorldTriangle {
        WorldTriangle {
            p,
            normals: [[0.0, 0.0, 1.0]; 3],
            face: [0.0, 0.0, 1.0],
            plate: false,
            node_id,
            selected: node_id == 2,
        }
    }

    fn dense_viewport(count: usize) -> Viewport {
        let mut viewport = Viewport {
            show_grid: false,
            accurate_depth: true,
            ..Default::default()
        };
        viewport.scene.triangles = (0..count - 2)
            .map(|i| {
                let x = (i % 100) as f64 - 50.0;
                let y = ((i / 100) % 100) as f64 - 50.0;
                face(
                    [
                        [x + 0.02, y - 0.02, 0.0],
                        [x + 0.10, y - 0.02, 0.0],
                        [x + 0.02, y - 0.10, 0.0],
                    ],
                    3,
                )
            })
            .collect();
        viewport.scene.triangles.push(face(
            [[-3.0, 3.0, 0.0], [3.0, 3.0, 0.0], [0.0, -3.0, 0.0]],
            1,
        ));
        viewport.scene.triangles.push(face(
            [[0.2, -0.2, 1.0], [0.9, -0.2, 1.0], [0.2, -0.9, 1.0]],
            2,
        ));
        viewport
    }

    fn test_camera(perspective: bool, zoom: f64, distance: f64) -> Camera {
        Camera {
            right: [1.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            eye: [0.0, 0.0, 1.0],
            target: [0.0; 3],
            scale: zoom,
            center: Pos2::new(64.0, 64.0),
            perspective,
            distance,
        }
    }

    fn owner(projection: &Projection, index: u32) -> Option<u64> {
        index
            .checked_sub(1)
            .and_then(|i| projection.raster_nodes.get(i as usize))
            .copied()
    }

    #[test]
    fn sample_exact_lod_matches_full_colour_and_pick_owners() {
        let mut viewport = dense_viewport(LOD_MIN_TRIANGLES + 2);
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(128.0));
        for (perspective, zoom, distance, dpi) in [
            (false, 1.0, 100.0, 1.0),
            (false, 8.0, 100.0, 1.375),
            (true, 0.5, 10.0, 1.375),
            (true, 2.0, 1000.0, 0.73),
        ] {
            let camera = test_camera(perspective, zoom, distance);
            let full = viewport.project_with_lod(camera, rect, dpi, true, 0, false);
            let lod = viewport.project(camera, rect, dpi, true, 0);
            assert_eq!(full.raster_size, lod.raster_size);
            assert_eq!(
                full.image.as_ref().map(|im| &im.pixels),
                lod.image.as_ref().map(|im| &im.pixels)
            );
            assert_eq!(full.raster_owners.len(), lod.raster_owners.len());
            for (&a, &b) in full.raster_owners.iter().zip(&lod.raster_owners) {
                assert_eq!(owner(&full, a), owner(&lod, b));
            }
            if !perspective && zoom == 1.0 {
                assert!(lod.raster_nodes.len() < full.raster_nodes.len());
                viewport.projected = Some(lod);
                assert_eq!(viewport.pick(Pos2::new(64.5, 64.5)), Some(2));
            }
        }
        let shapes = screen_geometry(&viewport.scene, test_camera(false, 1.0, 100.0));
        assert_eq!(
            shapes.iter().map(|s| s.triangles.len()).sum::<usize>(),
            viewport.scene.triangles.len()
        );
    }

    #[test]
    fn micro_lod_handles_pixel_boundary_winding_and_nonfinite_input() {
        let v = |x, y| RasterVertex {
            x,
            y,
            key: 1.0,
            rgb: [0.0; 3],
        };
        let hit = [v(0.25, 0.25), v(0.75, 0.25), v(0.25, 0.75)];
        assert!(raster_triangle_may_cover_sample(hit, [8, 8]));
        assert!(raster_triangle_may_cover_sample(
            [hit[0], hit[2], hit[1]],
            [8, 8]
        ));
        assert!(!raster_triangle_may_cover_sample(
            [v(0.01, 0.01), v(0.10, 0.01), v(0.01, 0.10)],
            [8, 8]
        ));
        assert!(raster_triangle_may_cover_sample(
            [v(f32::NAN, 0.0), hit[1], hit[2]],
            [8, 8]
        ));
        assert!(raster_triangle_may_cover_sample(
            [v(0.0, 0.0), v(3.0, 0.0), v(0.0, 3.0)],
            [8, 8]
        ));
    }

    #[test]
    #[ignore = "manual CPU projection benchmark; not presentation FPS or physical VRAM"]
    fn benchmark_sample_exact_lod() {
        use std::time::Instant;

        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(128.0));
        for count in [100_001, 200_000] {
            let viewport = dense_viewport(count);
            for zoom in [0.5, 1.0, 8.0] {
                let camera = test_camera(true, zoom, 100.0);
                for repeat in 0..7 {
                    for lod in [repeat % 2 == 0, repeat % 2 != 0] {
                        let start = Instant::now();
                        let projection = viewport.project_with_lod(camera, rect, 1.0, true, 0, lod);
                        let seconds = start.elapsed().as_secs_f64();
                        let submitted = projection.raster_nodes.len();
                        let texture_bytes = projection.raster_size.iter().product::<usize>() * 4;
                        std::hint::black_box(&projection);
                        println!(
                            "triangles={count} zoom={zoom} lod={lod} repeat={repeat} \
                             cpu_ms={} submitted={submitted} rgba_texture_bytes={texture_bytes}",
                            seconds * 1000.0
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn element_labels_name_points_curves_and_faces() {
        assert_eq!(ElementKind::Point.label(), "点");
        assert_eq!(ElementKind::Curve.label(), "曲線・経路");
        assert_eq!(ElementKind::Face.label(), "面");
    }
}

#[cfg(test)]
mod scene_normals_tests {
    use super::*;

    fn stock_meshes(file: &str) -> Vec<Arc<Mesh>> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples")
            .join(file);
        let project = persistence::load(&path).expect("load stock example");
        let mut evaluator = nodes::engine::Evaluator::default();
        let result = evaluator.evaluate(&project.graph, &|| false);
        let mut meshes = Vec::new();
        for tree in result.outputs.values().flatten() {
            for value in tree.branches.values().flatten() {
                if let Value::Mesh(mesh) = value {
                    meshes.push(Arc::clone(mesh));
                }
            }
        }
        meshes
    }

    fn bits(v: V3) -> [u64; 3] {
        v.map(f64::to_bits)
    }

    fn assert_same(mesh: &Mesh, label: &str) {
        let mut new = Scene::default();
        let mut old = Scene::default();
        add_mesh(&mut new, mesh, 7, true);
        add_mesh_reference(&mut old, mesh, 7, true);
        assert_eq!(new.triangles.len(), old.triangles.len(), "{label}");
        assert_eq!(new.invalid, old.invalid, "{label}");
        assert_eq!(new.reduced, old.reduced, "{label}");
        assert_eq!(new.total_triangles, old.total_triangles, "{label}");
        for (i, (a, b)) in new.triangles.iter().zip(&old.triangles).enumerate() {
            for k in 0..3 {
                assert_eq!(bits(a.p[k]), bits(b.p[k]), "{label} tri {i} p{k}");
                assert_eq!(
                    bits(a.normals[k]),
                    bits(b.normals[k]),
                    "{label} tri {i} n{k}"
                );
            }
            assert_eq!(bits(a.face), bits(b.face), "{label} tri {i} face");
            assert_eq!(a.plate, b.plate, "{label} tri {i} plate");
            assert_eq!((a.node_id, a.selected), (b.node_id, b.selected));
        }
    }

    #[test]
    fn stock_mesh_normals_are_bit_identical_to_reference() {
        let mut checked = 0;
        for file in ["01.morph", "02.morph", "05.morph"] {
            for mesh in stock_meshes(file) {
                assert!(!mesh.triangles.is_empty());
                assert_same(&mesh, file);
                checked += 1;
            }
        }
        assert!(checked >= 3);
    }

    #[test]
    fn crease_fan_invalid_and_degenerate_normals_match_reference() {
        // A 60-triangle fan around vertex 0 (valence above the 48 cap), a
        // folded crease, an out-of-range index, a NaN vertex and a degenerate face.
        let mut vertices = vec![[0.0, 0.0, 0.0]];
        let mut triangles = Vec::new();
        for i in 0..60 {
            let t = i as f64 / 60.0 * std::f64::consts::TAU;
            vertices.push([t.cos(), t.sin(), 0.2 * (3.0 * t).sin()]);
        }
        for i in 0..60u32 {
            triangles.push([0, 1 + i, 1 + (i + 1) % 60]);
        }
        vertices.push([0.0, 0.0, 5.0]);
        vertices.push([f64::NAN, 0.0, 0.0]);
        let top = 61u32;
        triangles.push([1, 2, top]);
        triangles.push([2, 1, top]);
        triangles.push([1, 1, 2]);
        triangles.push([0, 1, 999]);
        triangles.push([0, 1, 62]);
        let mesh = Mesh {
            vertices,
            triangles,
        };
        assert_same(&mesh, "synthetic");
    }

    #[test]
    fn no_surviving_face_matches_reference_and_builds_nothing() {
        let mesh = Mesh {
            vertices: vec![[0.0; 3], [1.0, 0.0, 0.0], [f64::NAN, 0.0, 0.0]],
            // out of range, non-finite vertex, and a zero-area face
            triangles: vec![[0, 1, 9], [0, 1, 2], [0, 0, 1]],
        };
        assert_same(&mesh, "all rejected");
        let mut scene = Scene::default();
        add_mesh(&mut scene, &mesh, 1, false);
        assert!(scene.triangles.is_empty());
        assert_eq!(scene.invalid, 3);
        assert_same(&Mesh::default(), "empty");
    }

    #[test]
    fn sparse_vertex_buffer_uses_compact_table_with_identical_normals() {
        // Few faces over a large, mostly unreferenced vertex buffer take the
        // compacted path; a shared vertex and a crease keep adjacency non-trivial.
        let mut vertices = vec![[0.0; 3]; 200_000];
        let ids = [10u32, 77_777, 199_999, 150_000, 42];
        vertices[10] = [0.0, 0.0, 0.0];
        vertices[77_777] = [1.0, 0.0, 0.0];
        vertices[199_999] = [0.0, 1.0, 0.0];
        vertices[150_000] = [1.0, 1.0, 0.3];
        vertices[42] = [0.5, 0.5, 2.0];
        let triangles = vec![
            [ids[0], ids[1], ids[2]],
            [ids[1], ids[3], ids[2]],
            [ids[1], ids[4], ids[3]],
        ];
        let mesh = Mesh {
            vertices,
            triangles,
        };
        assert!(mesh.vertices.len() > 3usize.saturating_mul(12).max(4096));
        assert_same(&mesh, "sparse");
    }

    /// Timing of the scene-rebuild normals on stock meshes, old vs new.
    /// `cargo test --release --locked --bin NODES scene_normals_timing -- --ignored --nocapture`
    #[test]
    #[ignore = "timing probe, not a correctness test"]
    fn scene_normals_timing() {
        for file in ["01.morph", "02.morph"] {
            let meshes = stock_meshes(file);
            // Scope: every Mesh in every evaluated output, not only the Output preview.
            println!(
                "{file}: {} meshes, {} triangles (all outputs)",
                meshes.len(),
                meshes.iter().map(|m| m.triangles.len()).sum::<usize>()
            );
            for (label, f) in [
                (
                    "old",
                    add_mesh_reference as fn(&mut Scene, &Mesh, u64, bool),
                ),
                ("new", add_mesh),
                ("old", add_mesh_reference),
                ("new", add_mesh),
            ] {
                let mut samples = Vec::new();
                for _ in 0..40 {
                    let start = std::time::Instant::now();
                    let mut scene = Scene::default();
                    for mesh in &meshes {
                        f(&mut scene, mesh, 1, false);
                    }
                    std::hint::black_box(&scene);
                    samples.push(start.elapsed().as_secs_f64() * 1e3);
                }
                samples.sort_by(f64::total_cmp);
                println!("{file} {label} add_mesh median {:.3} ms", samples[20]);
            }
        }
    }
}

#[cfg(test)]
mod near_depth_tests;

#[cfg(test)]
mod lod_motion_oracle_tests {
    use super::*;

    const SUBJECT: u64 = 42;

    // A single face centered on a real raster sample; the other retained
    // faces only activate dense-scene LOD and are well outside the view.
    fn face(center: V3, node_id: u64) -> WorldTriangle {
        let [x, y, z] = center;
        WorldTriangle {
            p: [
                [x, y - 0.4, z - 0.4],
                [x, y + 0.4, z - 0.4],
                [x, y, z + 0.4],
            ],
            normals: [[1.0, 0.0, 0.0]; 3],
            face: [1.0, 0.0, 0.0],
            plate: false,
            node_id,
            selected: node_id == SUBJECT,
        }
    }

    fn owners(projection: &Projection) -> impl Iterator<Item = Option<u64>> + '_ {
        projection.raster_owners.iter().map(|&id| {
            id.checked_sub(1)
                .and_then(|index| projection.raster_nodes.get(index as usize))
                .copied()
        })
    }

    fn replay(dense: bool, orthographic: bool) -> (Vec<usize>, bool) {
        let (mismatches, rgba_matches, _) =
            replay_with_cost(dense, orthographic, std::time::Duration::ZERO);
        (mismatches, rgba_matches)
    }

    /// `frame_cost` is the simulated time of every full projection, so the
    /// adaptive-shading budget never depends on how busy the host is.
    /// Also returns whether reduced shading was still active at the end.
    fn replay_with_cost(
        dense: bool,
        orthographic: bool,
        frame_cost: std::time::Duration,
    ) -> (Vec<usize>, bool, bool) {
        let ctx = egui::Context::default();
        let mut view = Viewport {
            orthographic,
            yaw: 0.0,
            pitch: 0.0,
            show_grid: false,
            first_fit: false,
            ..Default::default()
        };
        view.frame_budget.simulate_full_cost(frame_cost);
        let modifiers = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        let frame = |view: &mut Viewport, time, events, pending: bool| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(160.0))),
                    time: Some(time),
                    events,
                    modifiers,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        if pending {
                            view.show_previous(ui);
                        } else {
                            // The fixture installs its retained scene directly.
                            // The unchanged snapshot must reuse that scene.
                            view.show_snapshot(ui, Some(&[]), true, false);
                        }
                    });
                },
            )
        };
        let _ = frame(
            &mut view,
            0.0,
            vec![egui::Event::PointerMoved(Pos2::new(80.0, 80.0))],
            false,
        );
        let initial = view.projected.as_ref().expect("warm projection");
        let rect = initial.rect;
        let size = initial.raster_size;
        let center = view.camera(rect).center;
        let pixel = raster_position(rect, size, center);
        let sample = Pos2::new(
            rect.min.x + (pixel.x.floor() + 0.5) * rect.width() / size[0] as f32,
            rect.min.y + (pixel.y.floor() + 0.5) * rect.height() / size[1] as f32,
        );
        let offset = sample - center;
        // At scale 1.25 the face's 0.8-unit extent is exactly one
        // logical pixel. Keep the sample inside the face on both sides.
        view.target = [0.0, -f64::from(offset.x) / 1.25, f64::from(offset.y) / 1.25];
        view.span = f64::from(rect.width().min(rect.height())) / 1.20;
        let mut reference = Viewport {
            show_grid: false,
            orthographic,
            ..Default::default()
        };
        for p in face([0.0; 3], SUBJECT).p {
            view.scene.include(p);
            reference.scene.include(p);
        }
        reference.scene.triangles.push(face([0.0; 3], SUBJECT));
        if dense {
            view.scene
                .triangles
                .push(face([0.0, 10_000.0, 10_000.0], 7));
        }
        view.scene.triangles.push(face([0.0; 3], SUBJECT));
        if dense {
            view.scene
                .triangles
                .extend((1..LOD_MIN_TRIANGLES).map(|_| face([0.0, 10_000.0, 10_000.0], 7)));
            assert_eq!(view.scene.triangles.len(), LOD_MIN_TRIANGLES + 1);
        }
        view.generation = view.generation.wrapping_add(1);
        view.projected = None;

        // Exercise the real Ctrl+wheel handler, alternating across the
        // boundary while the previous completed scene remains installed.
        let speed = ctx.options(|options| options.input_options.scroll_zoom_speed);
        let wheel = ((1.30_f64 / 1.20).ln() / f64::from(speed)) as f32;
        let mut widths = Vec::new();
        let mut mismatched_frames = Vec::new();
        for (i, (direction, pending)) in [
            (0.0_f32, true),
            (1.0, true),
            (-1.0, true),
            (1.0, true),
            (-1.0, true),
            (1.0, true),
            (-1.0, true),
            (0.0, false),
            (0.0, false),
        ]
        .into_iter()
        .enumerate()
        {
            let events = if direction == 0.0 {
                vec![]
            } else {
                vec![egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: Vec2::new(0.0, direction * wheel),
                    modifiers,
                }]
            };
            let time = if i < 7 {
                (i + 1) as f64 * 0.016
            } else {
                i as f64
            };
            let _ = frame(&mut view, time, events, pending);
            let projection = view.projected.as_ref().expect("painted projection");
            assert_eq!(projection.rect, rect);
            assert!(projection.raster);
            // Main skips the texture upload while no face survives the
            // projection, so a texture is only required once one does.
            assert!(projection.raster_nodes.is_empty() || view.texture.is_some());
            let camera = view.camera(rect);
            let bbox = Rect::from_points(&face([0.0; 3], SUBJECT).p.map(|p| camera.project(p)));
            widths.push(bbox.width());
            let scale = raster_scale(rect, ctx.pixels_per_point());
            let expected = reference.project(camera, rect, scale, ctx.style().visuals.dark_mode, 0);
            assert_eq!(projection.raster_size, expected.raster_size);
            assert!(owners(&expected).any(|owner| owner == Some(SUBJECT)));
            reference.projected = Some(expected);
            let expected_pick = reference.pick(sample);
            assert_eq!(
                expected_pick,
                Some(SUBJECT),
                "full-detail reference must pick SUBJECT at the sample (frame {i})"
            );
            let actual_pick = view.pick(sample);
            assert_eq!(
                actual_pick,
                Some(SUBJECT),
                "painted projection must pick SUBJECT at the sample (frame {i})"
            );
            let expected = reference.projected.as_ref().expect("reference projection");
            if !owners(projection).eq(owners(expected)) || actual_pick != expected_pick {
                mismatched_frames.push(i);
            }
        }
        // The trace itself must cross the original threshold in both
        // directions, and the last two stationary frames must be below it.
        assert!(widths[..7].windows(2).any(|w| w[0] < 1.0 && w[1] > 1.0));
        assert!(widths[..7].windows(2).any(|w| w[0] > 1.0 && w[1] < 1.0));
        assert!(widths[7..].iter().all(|&width| width < 1.0));
        let camera = view.camera(rect);
        let scale = raster_scale(rect, ctx.pixels_per_point());
        let dark = ctx.style().visuals.dark_mode;
        let actual = view.project(camera, rect, scale, dark, 0);
        let expected = reference.project(camera, rect, scale, dark, 0);
        reference.projected = Some(expected);
        let expected = reference.projected.as_ref().expect("reference projection");
        assert!(
            owners(&actual).eq(owners(expected)),
            "final owners must match the full-detail reference"
        );
        let rgba_matches = actual.image.as_ref().map(|im| &im.pixels)
            == expected.image.as_ref().map(|im| &im.pixels);
        (mismatched_frames, rgba_matches, view.frame_budget.reduced())
    }

    #[test]
    fn lod_motion_sparse_oracle_is_visible_during_zoom_and_after_idle() {
        for orthographic in [true, false] {
            assert_eq!(replay(false, orthographic), (vec![], true));
        }
    }

    // Strict dense oracle in both budget modes. Zero-cost replay must match
    // full detail exactly. A simulated overrun may change only presentation
    // shading; owners and picking must still match the full-detail reference.
    // This replaces the legacy mismatch allowance and the separate host-time
    // flake replay so the expensive dense trace runs once per budget mode.
    #[test]
    fn lod_motion_dense_geometry_matches_full_detail_in_both_budget_modes() {
        for orthographic in [true, false] {
            let on_time = replay_with_cost(true, orthographic, std::time::Duration::ZERO);
            assert!(
                on_time.0.is_empty(),
                "on-time owner/pick mismatches={:?} orthographic={orthographic}",
                on_time.0
            );
            assert!(
                on_time.1,
                "on-time RGBA must match full detail; orthographic={orthographic}"
            );
            assert!(
                !on_time.2,
                "on-time replay must not use reduced shading; orthographic={orthographic}"
            );

            let overrun =
                replay_with_cost(true, orthographic, std::time::Duration::from_millis(30));
            assert!(
                overrun.0.is_empty(),
                "overrun owner/pick mismatches={:?} orthographic={orthographic}",
                overrun.0
            );
            assert!(
                !overrun.1,
                "overrun must differ only in presentation shading; orthographic={orthographic}"
            );
            assert!(
                overrun.2,
                "overrun replay must use reduced shading; orthographic={orthographic}"
            );
        }
    }
}

#[cfg(test)]
mod camera_switch_math_tests;

#[cfg(test)]
#[path = "viewport/interaction_boundary_tests.rs"]
mod interaction_boundary_tests;

#[cfg(test)]
#[path = "viewport/grid_spacing_baseline_tests.rs"]
mod grid_spacing_baseline_tests;

#[cfg(test)]
#[path = "viewport/frame_scaling_bench_tests.rs"]
mod frame_scaling_bench_tests;

#[cfg(test)]
#[path = "viewport/lod_motion_tests.rs"]
mod lod_motion_tests;
