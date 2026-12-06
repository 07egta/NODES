//! Snap-only adapter; no change to picking, camera gestures or the renderer.
use super::{BED_GRID_MM, Camera, MAX_VALUES, PreviewItem, Scene, V3, Viewport, valid};
use eframe::egui::{self, Pos2};
use nodes::model::Value;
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
}

pub(super) struct SnapFrame<'a> {
    pub scene: &'a Scene,
    pub items: &'a [PreviewItem],
    pub geometry_hash: Option<u64>,
    pub camera: Camera,
    pub cursor: Pos2,
    pub grid: Option<GridSnap>,
}

impl ViewportSnap {
    pub fn enabled(&self) -> bool {
        self.settings.enabled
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
                        let available = !matches!(kind, SnapKind::Center | SnapKind::Tangent);
                        ui.add_enabled(
                            available,
                            egui::Checkbox::new(&mut self.settings.modes[kind as usize], kind.label()),
                        );
                    }
                });
                ui.checkbox(&mut self.reference_enabled, "垂足の参照点を指定");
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
                ui.small("表示中のポリライン・三角形が対象。中心・接線には明示的な円データの接続が必要です。候補の表示のみで、ノード選択や形状は変更しません。");
            });
        if !self.settings.enabled {
            self.index = None;
            self.last = None;
        }
    }

    pub fn resolve(&mut self, frame: SnapFrame<'_>) -> Option<SnapHit> {
        if self.index.as_ref().is_none_or(|(hash, _)| *hash != frame.geometry_hash) {
            self.index = Some((frame.geometry_hash, build_index(frame.scene, frame.items)));
            self.last = None;
        }
        let key = QueryKey {
            camera: frame.camera,
            cursor: frame.cursor,
            settings: self.settings.clone(),
            reference: self.reference_enabled.then_some(self.reference),
            grid: frame.grid,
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
        let hit = self.index.as_ref()?.1.query(
            view,
            &key.settings,
            [f64::from(key.cursor.x), f64::from(key.cursor.y)],
            key.reference,
            key.grid,
        );
        self.last = Some((key, hit));
        hit
    }
}

fn build_index(scene: &Scene, items: &[PreviewItem]) -> SnapIndex {
    let mut primitives = Vec::with_capacity(
        scene.points.len() + scene.segments.len() + scene.triangles.len(),
    );
    primitives.extend(scene.points.iter().map(|p| SnapPrimitive {
        owner: p.node_id,
        geometry: SnapGeometry::Point {
            position: p.p,
            kind: SnapKind::Vertex,
        },
    }));
    // G-code preview lines are not editable model curves.
    primitives.extend(scene.segments.iter().filter(|s| s.color.is_none()).map(|s| {
        SnapPrimitive {
            owner: s.node_id,
            geometry: SnapGeometry::Segment {
                a: s.a,
                b: s.b,
                endpoints: false,
                midpoint: false,
            },
        }
    }));
    primitives.extend(scene.triangles.iter().map(|t| SnapPrimitive {
        owner: t.node_id,
        geometry: SnapGeometry::Triangle(t.p),
    }));
    // Do not call tessellation segment endpoints the endpoints of an entire
    // curve. Recover endpoints and length midpoint from original polylines.
    // When the scene is reduced, those source features may not be drawn.
    if !scene.reduced {
        for (owner, value) in items
            .iter()
            .flat_map(|item| {
                item.tree.branches.values().flatten().map(move |v| (item.node_id, v))
            })
            .take(MAX_VALUES)
        {
            if let Value::Curve(curve) = value
                && !curve.closed
            {
                add_polyline_features(&mut primitives, owner, &curve.points);
            }
        }
    }
    SnapIndex::new(primitives)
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
    fn invalid_polyline_is_not_advertised_as_an_exact_feature() {
        let mut features = Vec::new();
        add_polyline_features(&mut features, 7, &[[0.; 3], [f64::NAN, 1., 0.]]);
        assert!(features.is_empty());
    }
}
