//! Viewport grid and read-only planar coordinate probe.
//! Geometry snapping/selection and CAD command execution are separate consumers.
use std::hash::{Hash, Hasher};

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Shape, Stroke, Vec2};
use solidcraft_geom::{Plane, Vec2 as Local, Vec3 as World};

use super::{Camera, MIN_EYE_DISTANCE_FRACTION, V3, valid};

const MIN_STEP: f64 = 1.0e-12;
const MAX_STEP: f64 = 1.0e12;
const HALF_LINES: i32 = 26;

#[derive(Clone, Copy)]
pub(super) struct GridSettings {
    // None preserves the legacy, model-dependent floor. It is not a CAD plane.
    plane: Option<Plane>,
    fixed: bool,
    spacing: f64,
    snap: bool,
}

impl Default for GridSettings {
    fn default() -> Self {
        Self {
            plane: None,
            fixed: false,
            spacing: 10.0,
            snap: false,
        }
    }
}

#[derive(Clone, Copy)]
struct Layout {
    plane: Plane,
    requested: f64,
    drawn: f64,
    center: Local,
}

#[derive(Clone, Copy)]
struct Probe {
    raw: World,
    snapped: Option<World>,
}

fn adaptive_step(span: f64) -> f64 {
    let desired = (span / 13.0).max(1.0e-9);
    let power = 10.0_f64.powf(desired.log10().floor());
    let fraction = desired / power;
    power
        * if fraction < 2.0 {
            1.0
        } else if fraction < 5.0 {
            2.0
        } else {
            5.0
        }
}

fn magnitude(p: World) -> f64 {
    p.x.abs().max(p.y.abs()).max(p.z.abs())
}

fn world_valid(p: World) -> bool {
    valid(p.into())
}

// At remote origins the requested increment can be smaller than the
// representable coordinate spacing. Fail closed rather than promise precision.
fn precision_floor(p: World, uv: Local, plane: Plane) -> f64 {
    let scale = magnitude(p)
        .max(magnitude(plane.origin))
        .max(uv.x.abs())
        .max(uv.y.abs());
    scale * (4.0 * f64::EPSILON)
}

fn nearest(value: f64, spacing: f64) -> Option<f64> {
    let index = value / spacing;
    if !index.is_finite() || index.abs() >= 4_503_599_627_370_496.0 {
        return None;
    }
    let coordinate = index.round() * spacing;
    coordinate.is_finite().then_some(coordinate)
}

fn grid_point(plane: Plane, world: World, step: f64) -> Option<World> {
    let uv = plane.to_local(world);
    if !world_valid(world)
        || !(MIN_STEP..=MAX_STEP).contains(&step)
        || step < precision_floor(world, uv, plane)
    {
        return None;
    }
    let point = plane.to_world(Local::new(
        nearest(uv.x, step)?,
        nearest(uv.y, step)?,
    ));
    world_valid(point).then_some(point)
}

fn camera_plane_point(camera: Camera, screen: Pos2, plane: Plane) -> Option<World> {
    if !screen.x.is_finite()
        || !screen.y.is_finite()
        || !camera.scale.is_finite()
        || camera.scale <= 0.0
    {
        return None;
    }
    let target = World::from(camera.target);
    let eye = World::from(camera.eye);
    let x = f64::from(screen.x - camera.center.x) / camera.scale;
    let y = f64::from(camera.center.y - screen.y) / camera.scale;
    let offset = World::from(camera.right) * x + World::from(camera.up) * y;
    let (origin, direction) = if camera.perspective {
        (target + eye * camera.distance, offset - eye * camera.distance)
    } else {
        (target + offset, -eye)
    };
    // Reuse the kernel's scale-independent plane intersection.
    let point = plane.intersect_ray(origin, direction)?;
    if !world_valid(point)
        || (camera.perspective
            && ((point - origin).dot(direction) <= 0.0
                || camera.depth(point.into())
                    > camera.distance * (1.0 - MIN_EYE_DISTANCE_FRACTION)))
    {
        return None;
    }
    Some(point)
}

impl GridSettings {
    pub(super) fn set_plane(&mut self, plane: Option<Plane>) -> bool {
        // The kernel exposes public fields; reject malformed external planes.
        if let Some(p) = plane
            && (!world_valid(p.origin)
                || !p.x.is_finite()
                || !p.y.is_finite()
                || (p.x.len() - 1.0).abs() > 1.0e-10
                || (p.y.len() - 1.0).abs() > 1.0e-10
                || p.x.dot(p.y).abs() > 1.0e-10)
        {
            return false;
        }
        self.plane = plane;
        true
    }

    fn requested(self, span: f64) -> f64 {
        if self.fixed && (MIN_STEP..=MAX_STEP).contains(&self.spacing) {
            self.spacing
        } else {
            adaptive_step(span)
        }
    }

    fn layout(self, target: World, span: f64, ground: f64) -> Option<Layout> {
        let plane = self.plane.unwrap_or_else(|| Plane::XY.offset(ground));
        let uv = plane.to_local(target);
        if !target.is_finite() || !uv.is_finite() {
            return None;
        }
        let requested = self.requested(span);
        if !requested.is_finite() || requested <= 0.0 {
            return None;
        }
        // Thin using decimal multiples, never silently change the snap lattice.
        // The display and snap intervals are reported separately.
        let minimum = adaptive_step(span).max(precision_floor(target, uv, plane));
        let mut drawn = requested;
        for _ in 0..32 {
            if drawn >= minimum {
                break;
            }
            drawn *= 10.0;
        }
        if !drawn.is_finite() || drawn < minimum {
            return None;
        }
        Some(Layout {
            plane,
            requested,
            drawn,
            center: Local::new(nearest(uv.x, drawn)?, nearest(uv.y, drawn)?),
        })
    }

    pub(super) fn hash(self, h: &mut impl Hasher) {
        self.fixed.hash(h);
        self.spacing.to_bits().hash(h);
        self.plane.is_some().hash(h);
        if let Some(p) = self.plane {
            for v in [p.origin, p.x, p.y] {
                for x in <[f64; 3]>::from(v) {
                    x.to_bits().hash(h);
                }
            }
        }
        // Snap and Ctrl affect only the uncached coordinate hint.
    }

    // Returns a plane change for the viewport's single validated setter.
    pub(super) fn controls(&mut self, ui: &mut egui::Ui) -> Option<Option<Plane>> {
        let mut choice = self.plane;
        ui.horizontal_wrapped(|ui| {
            ui.label("3Dグリッド");
            let caption = match self.plane {
                None => "従来の床",
                Some(p) if p == Plane::XY => "XY",
                Some(p) if p == Plane::XZ => "XZ",
                Some(p) if p == Plane::YZ => "YZ",
                Some(_) => "作業平面",
            };
            egui::ComboBox::from_id_salt("viewport-grid-plane")
                .selected_text(caption)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut choice, None, "従来の床");
                    for (label, plane) in [
                        ("XY", Plane::XY),
                        ("XZ", Plane::XZ),
                        ("YZ", Plane::YZ),
                    ] {
                        ui.selectable_value(&mut choice, Some(plane), label);
                    }
                });
            ui.checkbox(&mut self.fixed, "固定間隔");
            if self.fixed {
                ui.add(
                    egui::DragValue::new(&mut self.spacing)
                        .range(MIN_STEP..=MAX_STEP)
                        .speed(0.1)
                        .max_decimals(12)
                        .suffix(" mm"),
                );
            }
            ui.add_enabled(
                choice.is_some(),
                egui::Checkbox::new(&mut self.snap, "格子スナップ"),
            )
            .on_hover_text("Ctrlで一時解除。現在は座標ヒント専用です。");
        });
        (choice != self.plane).then_some(choice)
    }

    fn effective(self, ctrl: bool) -> bool {
        self.plane.is_some() && self.snap && !ctrl
    }

    fn probe(self, camera: Camera, screen: Pos2, span: f64, ctrl: bool) -> Option<Probe> {
        let plane = self.plane?;
        let raw = camera_plane_point(camera, screen, plane)?;
        let snapped = if self.effective(ctrl) {
            grid_point(plane, raw, self.requested(span))
        } else {
            None
        };
        Some(Probe { raw, snapped })
    }

    pub(super) fn status(self, camera: Camera, span: f64, ground: f64, ctrl: bool) -> String {
        let Some(layout) = self.layout(camera.target.into(), span, ground) else {
            return "格子: 表示範囲外".into();
        };
        let state = if self.effective(ctrl) {
            "ON"
        } else if self.plane.is_some() && self.snap && ctrl {
            "Ctrl OFF"
        } else {
            "OFF"
        };
        let spacing = if layout.drawn == layout.requested {
            format!("{} mm", number(layout.drawn))
        } else {
            format!(
                "表示 {} / 格子 {} mm",
                number(layout.drawn),
                number(layout.requested)
            )
        };
        format!("格子 {spacing} · スナップ {state}")
    }

    pub(super) fn paint(
        self,
        shapes: &mut Vec<Shape>,
        camera: Camera,
        span: f64,
        ground: f64,
        dark: bool,
    ) {
        let Some(layout) = self.layout(camera.target.into(), span, ground) else {
            return;
        };
        let radius = f64::from(HALF_LINES) * layout.drawn;
        let center = layout.center;
        let mut line = |a: Local, b: Local, stroke: Stroke| {
            let a = layout.plane.to_world(a);
            let b = layout.plane.to_world(b);
            if let Some(points) = project_line(camera, a, b) {
                shapes.push(Shape::line_segment(points, stroke));
            }
        };
        for i in -HALF_LINES..=HALF_LINES {
            let offset = f64::from(i) * layout.drawn;
            let alpha = ((1.0 - f64::from(i.abs()) / 34.0)
                * if dark { 27.0 } else { 37.0 }) as u8;
            let color = if dark {
                Color32::from_rgba_unmultiplied(166, 193, 203, alpha)
            } else {
                Color32::from_rgba_unmultiplied(102, 132, 145, alpha)
            };
            let width = if i % 5 == 0 { 0.85 } else { 0.55 };
            line(
                Local::new(center.x + offset, center.y - radius),
                Local::new(center.x + offset, center.y + radius),
                Stroke::new(width, color),
            );
            line(
                Local::new(center.x - radius, center.y + offset),
                Local::new(center.x + radius, center.y + offset),
                Stroke::new(width, color),
            );
        }
        let alpha = if dark { 66 } else { 83 };
        if center.y.abs() <= radius {
            line(
                Local::new(center.x - radius, 0.0),
                Local::new(center.x + radius, 0.0),
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(190, 105, 96, alpha)),
            );
        }
        if center.x.abs() <= radius {
            line(
                Local::new(0.0, center.y - radius),
                Local::new(0.0, center.y + radius),
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(85, 149, 121, alpha)),
            );
        }
    }

    pub(super) fn paint_probe(
        self,
        painter: &egui::Painter,
        camera: Camera,
        screen: Pos2,
        span: f64,
        ctrl: bool,
        ink: Color32,
    ) {
        let rect = painter.clip_rect();
        let Some(probe) = self.probe(camera, screen, span, ctrl) else {
            return;
        };
        let point = probe.snapped.unwrap_or(probe.raw);
        let plane = self.plane.expect("probe requires a plane");
        let local = plane.to_local(point);
        if let Some(snapped) = probe.snapped {
            let p = camera.project(snapped.into());
            if rect.contains(p) {
                painter.circle_stroke(p, 5.0, Stroke::new(1.5, ink));
            }
        }
        let state = if self.effective(ctrl) && probe.snapped.is_none() {
            "格子精度不足・未吸着"
        } else if probe.snapped.is_some() {
            "格子吸着"
        } else {
            "未吸着"
        };
        painter.text(
            rect.min + Vec2::new(14.0, 43.0),
            Align2::LEFT_TOP,
            format!(
                "{state}  U,V {}, {} mm",
                number(local.x),
                number(local.y)
            ),
            FontId::proportional(10.0),
            ink,
        );
        painter.text(
            rect.min + Vec2::new(14.0, 56.0),
            Align2::LEFT_TOP,
            format!(
                "世界 XYZ {}, {}, {} mm",
                number(point.x),
                number(point.y),
                number(point.z)
            ),
            FontId::proportional(10.0),
            ink,
        );
    }
}

// Do not feed behind-near-plane coordinates into the perspective clamp.
// This is grid overlay clipping, not a change to the camera or renderer.
fn project_line(camera: Camera, mut a: World, mut b: World) -> Option<[Pos2; 2]> {
    if !a.is_finite() || !b.is_finite() {
        return None;
    }
    if camera.perspective {
        let limit = camera.distance * (1.0 - MIN_EYE_DISTANCE_FRACTION);
        let da = camera.depth(a.into());
        let db = camera.depth(b.into());
        if da > limit && db > limit {
            return None;
        }
        if da > limit {
            a = b + (a - b) * ((limit - db) / (da - db));
        } else if db > limit {
            b = a + (b - a) * ((limit - da) / (db - da));
        }
    }
    let points = [camera.project(a.into()), camera.project(b.into())];
    points
        .iter()
        .all(|p| p.x.is_finite() && p.y.is_finite())
        .then_some(points)
}

fn number(value: f64) -> String {
    // Shortest round-trippable f64 text: never collapse distinct remote
    // coordinates into the same six-significant-digit label.
    if value != 0.0 && value.abs() < 0.001 {
        format!("{value:e}")
    } else {
        value.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera(perspective: bool) -> Camera {
        Camera {
            right: [1.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            eye: [0.0, 0.0, 1.0],
            target: [0.0; 3],
            scale: 10.0,
            center: Pos2::new(400.0, 300.0),
            perspective,
            distance: 100.0,
        }
    }

    #[test]
    fn legacy_grid_remains_model_floor_and_auto_step() {
        let grid = GridSettings::default();
        let layout = grid.layout(World::ZERO, 140.0, -7.0).unwrap();
        assert_eq!(layout.plane.origin.z, -7.0);
        assert_eq!(layout.drawn, 10.0);
        assert!(!grid.effective(false));
        assert!(grid.probe(camera(false), Pos2::ZERO, 140.0, false).is_none());
    }

    #[test]
    fn tilted_translated_grid_quantizes_local_coordinates() {
        let plane = Plane::new(
            World::new(100.0, 200.0, 300.0),
            World::Y,
            World::Z,
        )
        .unwrap();
        let raw = plane.to_world(Local::new(-2.6, 7.4));
        assert_eq!(
            grid_point(plane, raw, 2.0),
            Some(World::new(100.0, 198.0, 308.0))
        );
        assert_eq!(
            grid_point(Plane::XY, World::new(-0.5, 0.5, 0.0), 1.0),
            Some(World::new(-1.0, 1.0, 0.0))
        );
    }

    #[test]
    fn large_world_and_tiny_origin_have_honest_precision_limits() {
        let remote = World::new(9.0e13 + 0.25, -9.0e13 + 0.5, 0.0);
        assert_eq!(grid_point(Plane::XY, remote, 0.25), Some(remote));
        assert!(grid_point(Plane::XY, remote, 1.0e-6).is_none());
        let tiny = grid_point(Plane::XY, World::new(2.4e-11, -3.6e-11, 0.0), 1.0e-11)
            .unwrap();
        assert!((tiny.x - 2.0e-11).abs() < 1.0e-25);
        assert!((tiny.y + 4.0e-11).abs() < 1.0e-25);
        assert!(grid_point(Plane::XY, World::new(f64::NAN, 0.0, 0.0), 1.0).is_none());
        assert!(grid_point(Plane::XY, World::ZERO, 0.0).is_none());
    }

    #[test]
    fn thinning_is_bounded_and_keeps_requested_lattice() {
        let grid = GridSettings {
            plane: Some(Plane::XY),
            fixed: true,
            spacing: 0.01,
            snap: true,
        };
        let layout = grid.layout(World::ZERO, 1000.0, 0.0).unwrap();
        assert_eq!(layout.requested, 0.01);
        assert!((layout.drawn - 100.0).abs() < 1.0e-10);
        let mut shapes = Vec::new();
        grid.paint(&mut shapes, camera(false), 1000.0, 0.0, false);
        assert_eq!(shapes.len(), 108);
        let status = grid.status(camera(false), 1000.0, 0.0, false);
        assert!(status.contains(&format!(
            "表示 {} / 格子 0.01 mm",
            number(layout.drawn)
        )));
    }

    #[test]
    fn screen_probe_reuses_plane_intersection_for_both_projection_modes() {
        let grid = GridSettings {
            plane: Some(Plane::XY),
            fixed: true,
            spacing: 1.0,
            snap: true,
        };
        for perspective in [false, true] {
            let camera = camera(perspective);
            let world = World::new(2.4, -3.6, 0.0);
            let screen = camera.project(world.into());
            let probe = grid.probe(camera, screen, 140.0, false).unwrap();
            assert!(probe.raw.dist(world) < 1.0e-12);
            assert_eq!(probe.snapped, Some(World::new(2.0, -4.0, 0.0)));
            let bypass = grid.probe(camera, screen, 140.0, true).unwrap();
            assert_eq!(bypass.raw, probe.raw);
            assert_eq!(bypass.snapped, None);
            assert!(grid.probe(camera, screen, 140.0, false).unwrap().snapped.is_some());
        }
    }

    #[test]
    fn coordinate_labels_preserve_remote_increments_and_small_nonzero_values() {
        for value in [9.0e13, 9.0e13 + 0.25, -1.0e-11, 0.0, 0.123456789] {
            assert_eq!(number(value).parse::<f64>().unwrap(), value);
        }
        assert_ne!(number(9.0e13), number(9.0e13 + 0.25));
    }

    #[test]
    fn parallel_invalid_or_behind_eye_has_no_coordinate() {
        assert!(camera_plane_point(camera(false), Pos2::new(400.0, 300.0), Plane::YZ).is_none());
        assert!(camera_plane_point(
            camera(true),
            Pos2::new(400.0, 300.0),
            Plane::XY.offset(110.0),
        )
        .is_none());
        let mut grid = GridSettings::default();
        assert!(!grid.set_plane(Some(Plane {
            x: World::ZERO,
            ..Plane::XY
        })));
        assert!(grid.plane.is_none());
    }
}
