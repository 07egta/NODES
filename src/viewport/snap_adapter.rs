//! Snap-only adapter; no change to picking, camera gestures or the renderer.
use super::{
    BED_GRID_MM, Camera, MAX_SEGMENTS, MAX_VALUES, PreviewItem, Scene, V3, Viewport, valid,
};
use eframe::egui::{self, Pos2};
use nodes::model::{Curve, Value};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

mod conic;
use nodes::object_snap::{
    GridSnap, SnapGeometry, SnapHit, SnapIndex, SnapKind, SnapPrimitive, SnapSettings, SnapView,
};

#[derive(Default)]
pub(super) struct ViewportSnap {
    settings: SnapSettings,
    reference_enabled: bool,
    reference: V3,
    index: Option<(Option<u64>, SnapIndex)>,
    last: Option<(QueryKey, Option<SnapHit>)>,
}

#[derive(PartialEq)]
struct QueryKey {
    camera: Camera,
    cursor: Pos2,
    settings: SnapSettings,
    reference: Option<V3>,
    grid: Option<GridSnap>,
    section: Option<super::section_display::Plane>,
}

pub(super) struct SnapFrame<'a> {
    pub scene: &'a Scene,
    pub items: &'a [PreviewItem],
    pub geometry_hash: Option<u64>,
    pub camera: Camera,
    pub cursor: Pos2,
    pub grid: Option<GridSnap>,
    pub section: Option<super::section_display::Plane>,
}

impl ViewportSnap {
    /// Ctrl temporarily bypasses the hint, without changing persistent settings.
    pub fn enabled_for(&self, ctrl: bool) -> bool {
        self.settings.enabled && !ctrl
    }

    #[cfg(test)]
    pub(super) fn enable_for_test(&mut self) {
        self.settings.enabled = true;
    }

    #[cfg(test)]
    pub(super) fn enable_only_for_test(&mut self, kind: SnapKind) {
        self.settings.enabled = true;
        self.settings.modes = [false; 11];
        self.settings.modes[kind as usize] = true;
        self.last = None;
    }

    #[cfg(test)]
    pub(super) fn last_hit_for_test(&self) -> Option<SnapHit> {
        self.last.as_ref().and_then(|(_, hit)| *hit)
    }

    pub fn status(&self, ctrl: bool) -> &'static str {
        if !self.settings.enabled {
            "3D候補 OFF"
        } else if ctrl {
            "3D候補 一時OFF (Ctrl)"
        } else {
            "3D候補 ON"
        }
    }

    pub fn controls(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("3D オブジェクトスナップ")
            .default_open(false)
            .show(ui, |ui| {
                ui.checkbox(&mut self.settings.enabled, "スナップ候補を表示");
                if !self.settings.enabled {
                    return;
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label("画面許容距離");
                    ui.add(
                        egui::DragValue::new(&mut self.settings.aperture)
                            .range(2.0..=32.0)
                            .suffix(" pt"),
                    );
                    ui.label("交差許容誤差");
                    ui.add(
                        egui::DragValue::new(&mut self.settings.tolerance)
                            .range(1e-9..=1.0)
                            .speed(1e-6)
                            .suffix(" mm"),
                    );
                });
                ui.horizontal_wrapped(|ui| {
                    for kind in SnapKind::ALL {
                        ui.checkbox(&mut self.settings.modes[kind as usize], kind.label());
                    }
                });
                ui.checkbox(&mut self.reference_enabled, "垂足・接線の参照点を指定");
                if self.reference_enabled {
                    ui.horizontal_wrapped(|ui| {
                        for (axis, value) in ["X", "Y", "Z"].into_iter().zip(&mut self.reference) {
                            ui.label(axis);
                            ui.add(
                                egui::DragValue::new(value)
                                    .range(-1e14..=1e14)
                                    .suffix(" mm"),
                            );
                        }
                    });
                }
                ui.small("厳密な円・円弧の中心や接線、曲線の端点・中点に対応します。近似プレビューには「近似」と表示します。候補の表示のみで、ノード選択や形状は変更しません。");
            });
        if !self.settings.enabled {
            self.index = None;
            self.last = None;
        }
    }

    pub fn resolve(&mut self, frame: SnapFrame<'_>) -> Option<SnapHit> {
        if self
            .index
            .as_ref()
            .is_none_or(|(hash, _)| *hash != frame.geometry_hash)
        {
            self.index = Some((frame.geometry_hash, build_index(frame.scene, frame.items)));
            self.last = None;
        }
        let key = QueryKey {
            camera: frame.camera,
            cursor: frame.cursor,
            settings: self.settings.clone(),
            reference: self.reference_enabled.then_some(self.reference),
            grid: frame.grid,
            section: frame.section,
        };
        if let Some((previous, hit)) = &self.last
            && *previous == key
        {
            return *hit;
        }
        let camera = frame.camera;
        let view = SnapView {
            target: camera.target,
            right: camera.right,
            up: camera.up,
            eye: camera.eye,
            center: [f64::from(camera.center.x), f64::from(camera.center.y)],
            scale: camera.scale,
            perspective: camera.perspective.then_some(camera.distance),
        };
        let hit = self.index.as_ref()?.1.query_visible(
            view,
            &key.settings,
            [f64::from(key.cursor.x), f64::from(key.cursor.y)],
            key.reference,
            key.grid,
            |position| key.section.is_none_or(|plane| plane.contains(position)),
        );
        self.last = Some((key, hit));
        hit
    }
}

fn build_index(scene: &Scene, items: &[PreviewItem]) -> SnapIndex {
    let mut primitives =
        Vec::with_capacity(scene.points.len() + scene.segments.len() + scene.triangles.len());
    primitives.extend(scene.points.iter().map(|p| SnapPrimitive {
        owner: p.node_id,
        geometry: SnapGeometry::Point {
            position: p.p,
            kind: SnapKind::Vertex,
        },
    }));
    let values = || {
        items
            .iter()
            .flat_map(|item| {
                item.tree
                    .branches
                    .values()
                    .flatten()
                    .map(move |v| (item.node_id, v))
            })
            .take(MAX_VALUES)
    };
    let mut drawn = BTreeMap::<u64, usize>::new();
    for s in scene.segments.iter().filter(|s| s.color.is_none()) {
        *drawn.entry(s.node_id).or_default() += 1;
    }
    let mut expected = BTreeMap::<u64, usize>::new();
    let mut preview_surfaces = BTreeSet::new();
    for (owner, value) in values() {
        match value {
            Value::Curve(curve) => {
                let count = if curve.points.len() > MAX_SEGMENTS + 1 {
                    MAX_SEGMENTS + 1
                } else {
                    curve_spans(&curve.points, curve.closed).count()
                };
                let n = expected.entry(owner).or_default();
                *n = n.saturating_add(count);
            }
            Value::Surface(_) | Value::Solid(_) | Value::Brep(_) | Value::Cage(_) => {
                preview_surfaces.insert(owner);
            }
            _ => {}
        }
    }
    // Match per-owner visible chord counts rather than a global reduced flag:
    // a giant unrelated mesh must not disable a small exact circle.
    let complete = |owner| {
        expected
            .get(&owner)
            .is_some_and(|n| *n > 0 && drawn.get(&owner) == Some(n))
    };
    primitives.extend(
        scene
            .segments
            .iter()
            .filter(|s| s.color.is_none() && !complete(s.node_id))
            .map(|s| SnapPrimitive {
                owner: s.node_id,
                geometry: SnapGeometry::PreviewSegment { a: s.a, b: s.b },
            }),
    );
    primitives.extend(scene.triangles.iter().map(|t| SnapPrimitive {
        owner: t.node_id,
        // A tessellation diagonal is not a CAD topological edge.
        geometry: if preview_surfaces.contains(&t.node_id) {
            SnapGeometry::PreviewTriangle(t.p)
        } else {
            SnapGeometry::Triangle(t.p)
        },
    }));
    // Bounded, deterministic work budget for exact arc-length inversions.
    // If a curve cannot complete, omit its midpoint rather than advertise
    // the midpoint of a display approximation as an exact location.
    let remaining = Cell::new(20_000_usize);
    let cancelled = || {
        let left = remaining.get();
        remaining.set(left.saturating_sub(1));
        left == 0
    };
    for (owner, value) in values() {
        if let Value::Curve(curve) = value
            && complete(owner)
        {
            add_source_curve(&mut primitives, owner, curve, &cancelled);
        }
    }
    SnapIndex::new(primitives)
}

fn curve_spans(points: &[V3], closed: bool) -> impl Iterator<Item = (V3, V3)> + '_ {
    let closing = if closed && points.len() > 1 {
        Some((points[points.len() - 1], points[0]))
    } else {
        None
    };
    points
        .windows(2)
        .map(|p| (p[0], p[1]))
        .chain(closing)
        .filter(|(a, b)| valid(*a) && valid(*b) && a != b)
}

fn add_source_curve(
    out: &mut Vec<SnapPrimitive>,
    owner: u64,
    curve: &Curve,
    cancelled: &dyn Fn() -> bool,
) {
    if curve.points.len() < 2 || curve.points.len() > MAX_SEGMENTS + 1 {
        return;
    }
    if let Some(g) = &curve.geometry
        && let Some(arc) = conic::circular_arc(g)
    {
        out.push(SnapPrimitive {
            owner,
            geometry: arc,
        });
        return;
    }
    // Degree one has an exact straight locus; the existing preview includes
    // its mandatory knot corners. Higher degrees use display-only chords.
    let linear = curve
        .geometry
        .as_ref()
        .is_none_or(|g| g.as_nurbs().is_some_and(|n| n.degree() == 1));
    out.extend(
        curve_spans(&curve.points, curve.closed).map(|(a, b)| SnapPrimitive {
            owner,
            geometry: if linear {
                SnapGeometry::Segment {
                    a,
                    b,
                    endpoints: false,
                    midpoint: false,
                }
            } else {
                SnapGeometry::PreviewSegment { a, b }
            },
        }),
    );
    if curve.closed {
        return;
    }
    let Some(g) = &curve.geometry else {
        add_polyline_features(out, owner, &curve.points);
        return;
    };
    let mut feature = |kind, position| {
        if valid(position) {
            out.push(SnapPrimitive {
                owner,
                geometry: SnapGeometry::Point { kind, position },
            });
        }
    };
    for t in [0.0, 1.0] {
        if let Ok(p) = g.point(t) {
            feature(SnapKind::Endpoint, p);
        }
    }
    if !cancelled()
        && let Ok(table) = g.length_table(cancelled)
        && let Ok(t) = table.parameter(g, table.total() * 0.5, cancelled)
        && let Ok(p) = g.point(t)
    {
        feature(SnapKind::Midpoint, p);
    }
}

fn length(a: V3, b: V3) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1]).hypot(b[2] - a[2])
}

fn add_polyline_features(out: &mut Vec<SnapPrimitive>, owner: u64, points: &[V3]) {
    if points.len() < 2 || !points.iter().all(|p| valid(*p)) {
        return;
    }
    let mut push = |position, kind| {
        out.push(SnapPrimitive {
            owner,
            geometry: SnapGeometry::Point { position, kind },
        });
    };
    let first = points[0];
    let last = points[points.len() - 1];
    push(first, SnapKind::Endpoint);
    push(last, SnapKind::Endpoint);
    let total: f64 = points.windows(2).map(|p| length(p[0], p[1])).sum();
    if total <= 0.0 || !total.is_finite() {
        return;
    }
    let mut remaining = total * 0.5;
    for pair in points.windows(2) {
        let len = length(pair[0], pair[1]);
        if len > 0.0 && remaining <= len {
            let t = remaining / len;
            push(
                std::array::from_fn(|i| pair[0][i] + (pair[1][i] - pair[0][i]) * t),
                SnapKind::Midpoint,
            );
            return;
        }
        remaining -= len;
    }
}

/// Match the already drawn XY grid, including the build-plate offset and cap.
pub(super) fn grid_for(viewport: &Viewport, camera: Camera) -> Option<GridSnap> {
    if !viewport.show_grid {
        return None;
    }
    if let Some(bed) = viewport.bed_plan() {
        let x0 = bed.center[0] - bed.volume[0] * 0.5;
        let y0 = bed.center[1] - bed.volume[1] * 0.5;
        let nx = (bed.volume[0] / BED_GRID_MM).floor().min(200.0);
        let ny = (bed.volume[1] / BED_GRID_MM).floor().min(200.0);
        return Some(GridSnap {
            origin: [x0, y0, bed.ground],
            step: BED_GRID_MM,
            extent: Some([[x0, y0], [x0 + nx * BED_GRID_MM, y0 + ny * BED_GRID_MM]]),
        });
    }
    let desired = (viewport.span / 13.0).max(1e-9);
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
    let x = (camera.target[0] / step).round() * step;
    let y = (camera.target[1] / step).round() * step;
    let z = viewport.scene.bounds.map_or(0.0, |b| b.min[2].min(0.0));
    let radius = 26.0 * step;
    Some(GridSnap {
        origin: [x, y, z],
        step,
        extent: Some([[x - radius, y - radius], [x + radius, y + radius]]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctrl_bypasses_snap_without_changing_settings() {
        let mut snap = ViewportSnap::default();
        assert!(!snap.enabled_for(false));
        assert_eq!(snap.status(true), "3D候補 OFF");
        snap.settings.enabled = true;
        assert!(snap.enabled_for(false));
        assert_eq!(snap.status(false), "3D候補 ON");
        assert!(!snap.enabled_for(true));
        assert_eq!(snap.status(true), "3D候補 一時OFF (Ctrl)");
        assert!(snap.enabled_for(false));
        assert!(snap.settings.enabled);
    }

    #[test]
    fn midpoint_is_half_the_polyline_length_not_a_tessellation_vertex() {
        let mut features = Vec::new();
        add_polyline_features(
            &mut features,
            7,
            &[[0., 0., 0.], [1., 0., 0.], [1., 4., 0.]],
        );
        assert_eq!(features.len(), 3);
        assert!(matches!(
            features[2].geometry,
            SnapGeometry::Point { position, kind: SnapKind::Midpoint }
                if position == [1., 1.5, 0.]
        ));
    }

    #[test]
    fn camera_resize_and_logical_dpi_preserve_feature_snap_coordinates() {
        use eframe::egui::{Rect, Vec2};
        use nodes::curve_geometry::CurveGeometry;
        use nodes::model::Tree;
        use std::sync::Arc;

        let center = [8.0, 8.0, 0.0];
        let circle = CurveGeometry::circle(center, [0.0, 0.0, 1.0], 3.0).unwrap();
        let circle_points = (0..32)
            .map(|i| circle.point(f64::from(i) / 32.0).unwrap())
            .collect();
        let items = [
            PreviewItem {
                node_id: 1,
                selected: false,
                tree: Tree::single(Value::Curve(Arc::new(Curve {
                    points: vec![[-12.0, -8.0, 0.0], [-4.0, -8.0, 0.0]],
                    closed: false,
                    geometry: None,
                }))),
            },
            PreviewItem {
                node_id: 2,
                selected: false,
                tree: Tree::single(Value::Curve(Arc::new(Curve {
                    points: circle_points,
                    closed: true,
                    geometry: Some(circle),
                }))),
            },
        ];
        let tall = Vec2::new(240.0, 800.0);
        let wide = Vec2::new(800.0, 240.0);
        for orthographic in [true, false] {
            let mut view = Viewport {
                first_fit: false,
                last_size: tall,
                orthographic,
                ..Default::default()
            };
            view.set_view("top");
            view.ensure_scene(&items);
            view.fit_cached();
            let mut snap = ViewportSnap::default();
            snap.settings.enabled = true;
            let generation = view.generation;
            for size in [tall, wide] {
                view.resize_camera(size);
                let rect = Rect::from_min_size(Pos2::new(24.0, 32.0), size);
                let camera = view.camera(rect);
                for (kind, expected, owner) in [
                    (SnapKind::Endpoint, [-12.0, -8.0, 0.0], Some(1)),
                    (SnapKind::Midpoint, [-8.0, -8.0, 0.0], Some(1)),
                    (SnapKind::Center, center, Some(2)),
                    (SnapKind::Grid, [0.0; 3], None),
                ] {
                    snap.settings.modes = [false; 11];
                    snap.settings.modes[kind as usize] = true;
                    let rendered = camera.project(expected);
                    assert!(rect.contains(rendered));
                    // Synthetic physical -> logical input conversion. The
                    // adapter consumes the same camera as the rasterizer.
                    for dpi in [1.0_f32, 1.25, 1.5, 2.0] {
                        let physical = (rendered.to_vec2() + Vec2::new(3.0, -2.0)) * dpi;
                        let cursor = Pos2::new(physical.x / dpi, physical.y / dpi);
                        let hit = snap
                            .resolve(SnapFrame {
                                scene: &view.scene,
                                items: &items,
                                geometry_hash: view.geometry_hash,
                                camera,
                                cursor,
                                grid: grid_for(&view, camera),
                                section: None,
                            })
                            .expect("visible feature must snap");
                        assert_eq!(hit.kind, kind);
                        assert_eq!(hit.owner, owner);
                        for (actual, target) in hit.position.into_iter().zip(expected) {
                            assert!((actual - target).abs() < 1.0e-9);
                        }
                        let hint = Pos2::new(hit.screen[0] as f32, hit.screen[1] as f32);
                        assert!(hint.distance(rendered) < 0.001);
                        // Grid points are exact lattice positions; only
                        // tessellated surfaces and display chords are approximate.
                        assert!(!hit.approximate);
                    }
                }
            }
            assert_eq!(view.generation, generation);
        }
    }

    #[test]
    fn invalid_polyline_is_not_advertised_as_an_exact_feature() {
        let mut features = Vec::new();
        add_polyline_features(&mut features, 7, &[[0.; 3], [f64::NAN, 1., 0.]]);
        assert!(features.is_empty());
    }
}

#[cfg(test)]
mod section_plane_tests {
    use super::*;

    #[test]
    fn section_query_rejects_nearer_hidden_candidate_and_reacts_at_same_cursor() {
        let items = [
            PreviewItem {
                node_id: 1,
                selected: false,
                tree: nodes::model::Tree::single(Value::Point([-0.5, 0., 0.])),
            },
            PreviewItem {
                node_id: 2,
                selected: false,
                tree: nodes::model::Tree::single(Value::Point([0.5, 0., 0.])),
            },
        ];
        let mut view = Viewport {
            first_fit: false,
            span: 220.,
            ..Default::default()
        };
        view.set_view("top");
        view.ensure_scene(&items);
        let rect = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 600.));
        let camera = view.camera(rect);
        let cursor = camera.project([-0.5, 0., 0.]);
        assert!(cursor.distance(camera.project([0.5, 0., 0.])) < 10.);
        let mut snap = ViewportSnap::default();
        snap.enable_for_test();
        let plane = |keep_positive| {
            Some(super::super::section_display::Plane {
                axis: super::super::section_display::Axis::X,
                position: 0.,
                keep_positive,
            })
        };
        let query = |snap: &mut ViewportSnap, section| {
            snap.resolve(SnapFrame {
                scene: &view.scene,
                items: &items,
                geometry_hash: view.geometry_hash,
                camera,
                cursor,
                grid: None,
                section,
            })
            .unwrap()
        };
        assert_eq!(query(&mut snap, None).owner, Some(1));
        assert_eq!(query(&mut snap, plane(true)).owner, Some(2));
        assert_eq!(query(&mut snap, plane(false)).owner, Some(1));
        snap.settings.modes = [false; 11];
        snap.settings.modes[SnapKind::Grid as usize] = true;
        let grid = GridSnap {
            origin: [-0.5, 0., 0.],
            step: 5.,
            extent: None,
        };
        let grid_hit = snap
            .resolve(SnapFrame {
                scene: &view.scene,
                items: &items,
                geometry_hash: view.geometry_hash,
                camera,
                cursor,
                grid: Some(grid),
                section: plane(true),
            })
            .expect("the displayed grid is not sectioned");
        assert_eq!(grid_hit.kind, SnapKind::Grid);
        assert_eq!(grid_hit.position, [-0.5, 0., 0.]);
        snap.settings.modes = SnapSettings::default().modes;

        assert_eq!(query(&mut snap, None).owner, Some(1));
    }
}
