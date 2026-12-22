//! Session-only section display. Operates on bounded preview primitives, never on
//! evaluated Trees, precise geometry, export sources or manufacturing reports.

use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum Axis {
    #[default]
    X,
    Y,
    Z,
}

impl Axis {
    fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
            Self::Z => 2,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Plane {
    pub(super) axis: Axis,
    pub(super) position: f64,
    pub(super) keep_positive: bool,
}

impl Plane {
    fn distance(self, point: V3) -> f64 {
        let distance = point[self.axis.index()] - self.position;
        if self.keep_positive {
            distance
        } else {
            -distance
        }
    }

    pub(super) fn contains(self, point: V3) -> bool {
        self.distance(point) >= 0.0
    }

    fn crossing(self, a: V3, b: V3, da: f64, db: f64) -> (V3, f64) {
        // Inputs are finite preview coordinates, bounded by MAX_COORDINATE.
        // Opposite signs mean the denominator cannot cancel.
        let t = (da / (da - db)).clamp(0.0, 1.0);
        let mut point = mix(a, b, t);
        point[self.axis.index()] = self.position;
        (point, t)
    }

    pub(super) fn caption(self) -> String {
        let sign = if self.keep_positive { "≥" } else { "≤" };
        format!(
            "断面（表示のみ） {} {sign} {} mm",
            self.axis.label(),
            self.position
        )
    }

    pub(super) fn hash_into(self, h: &mut impl Hasher) {
        self.axis.hash(h);
        self.position.to_bits().hash(h);
        self.keep_positive.hash(h);
    }
}

fn mix(a: V3, b: V3, t: f64) -> V3 {
    std::array::from_fn(|i| (1.0 - t) * a[i] + t * b[i])
}

#[derive(Default)]
pub(super) struct Settings {
    pub(super) enabled: bool,
    pub(super) axis: Axis,
    pub(super) position: f64,
    pub(super) keep_positive: bool,
}

impl Settings {
    pub(super) fn plane(&self) -> Option<Plane> {
        (self.enabled && self.position.is_finite() && self.position.abs() <= MAX_COORDINATE)
            .then_some(Plane {
                axis: self.axis,
                position: self.position,
                keep_positive: self.keep_positive,
            })
    }

    pub(super) fn controls(&mut self, ui: &mut egui::Ui, bounds: Option<Bounds>) {
        ui.horizontal_wrapped(|ui| {
            if ui.checkbox(&mut self.enabled, "断面表示").changed()
                && self.enabled
                && let Some(bounds) = bounds
            {
                self.position = bounds.center()[self.axis.index()];
            }
            if !self.enabled {
                return;
            }

            let previous_axis = self.axis;
            egui::ComboBox::from_id_salt("section-axis")
                .selected_text(self.axis.label())
                .show_ui(ui, |ui| {
                    for axis in [Axis::X, Axis::Y, Axis::Z] {
                        ui.selectable_value(&mut self.axis, axis, axis.label());
                    }
                });
            if previous_axis != self.axis
                && let Some(bounds) = bounds
            {
                self.position = bounds.center()[self.axis.index()];
            }
            ui.checkbox(&mut self.keep_positive, "正側を残す")
                .on_hover_text("外すと負側を残します。座標は世界座標です");

            let range = bounds.map(|b| (b.min[self.axis.index()], b.max[self.axis.index()]));
            let speed = range.map_or(0.1, |(min, max)| {
                ((max - min) * 0.001).clamp(1.0e-12, 1.0e10)
            });
            let before = self.position;
            ui.add(
                egui::DragValue::new(&mut self.position)
                    .speed(speed)
                    .range(-MAX_COORDINATE..=MAX_COORDINATE)
                    .suffix(" mm"),
            )
            .on_hover_text("切る位置を数値入力できます");
            if !self.position.is_finite() {
                self.position = before;
            }
            if let Some((min, max)) = range
                && max > min
            {
                // Normalized slider: changing it cannot silently clamp a
                // manually entered world position outside the model bounds.
                let mut fraction = ((self.position - min) / (max - min)).clamp(0.0, 1.0);
                if ui
                    .add(egui::Slider::new(&mut fraction, 0.0..=1.0).show_value(false))
                    .on_hover_text("形状の範囲内で断面位置を動かす")
                    .changed()
                {
                    self.position = min + fraction * (max - min);
                }
            }
        });
        if self.enabled {
            ui.label(
                "表示用の切断のみ（断面の塗りつぶしなし）。寸法・体積・書き出しは元の形状です。",
            );
        }
    }
}

#[derive(Clone, Copy)]
struct ClipVertex {
    p: V3,
    normal: V3,
}

fn triangle_clip(triangle: &WorldTriangle, plane: Plane) -> [Option<WorldTriangle>; 2] {
    let vertices: [ClipVertex; 3] = std::array::from_fn(|i| ClipVertex {
        p: triangle.p[i],
        normal: triangle.normals[i],
    });
    // A triangle intersected by one plane produces at most four vertices.
    let mut polygon = [vertices[0]; 4];
    let mut len = 0;
    let mut previous = vertices[2];
    let mut da = plane.distance(previous.p);
    for current in vertices {
        let db = plane.distance(current.p);
        // Boundary endpoints are already included by the inside test. Only
        // strict crossings need a new point, avoiding duplicate endpoints.
        if (da < 0.0 && db > 0.0) || (da > 0.0 && db < 0.0) {
            let (p, t) = plane.crossing(previous.p, current.p, da, db);
            polygon[len] = ClipVertex {
                p,
                normal: normalize(mix(previous.normal, current.normal, t)),
            };
            len += 1;
        }
        if db >= 0.0 {
            polygon[len] = current;
            len += 1;
        }
        previous = current;
        da = db;
    }
    let make = |indices: [usize; 3]| WorldTriangle {
        p: indices.map(|i| polygon[i].p),
        normals: indices.map(|i| polygon[i].normal),
        face: triangle.face,
        plate: triangle.plate,
        node_id: triangle.node_id,
        selected: triangle.selected,
    };
    [
        (len >= 3).then(|| make([0, 1, 2])),
        (len == 4).then(|| make([0, 2, 3])),
    ]
}

fn segment_clip(segment: &WorldSegment, plane: Plane) -> Option<WorldSegment> {
    let da = plane.distance(segment.a);
    let db = plane.distance(segment.b);
    let (a, b) = match (da >= 0.0, db >= 0.0) {
        (false, false) => return None,
        (true, true) => (segment.a, segment.b),
        (true, false) => (segment.a, plane.crossing(segment.a, segment.b, da, db).0),
        (false, true) => (plane.crossing(segment.a, segment.b, da, db).0, segment.b),
    };
    (a != b).then_some(WorldSegment {
        a,
        b,
        node_id: segment.node_id,
        selected: segment.selected,
        color: segment.color,
    })
}

pub(super) fn clipped_scene(source: &Scene, plane: Plane) -> Scene {
    // Do not copy source trees, reports or retained Arc allocations.
    let mut scene = Scene {
        reduced: source.reduced,
        invalid: source.invalid,
        ..Scene::default()
    };
    for triangle in &source.triangles {
        for clipped in triangle_clip(triangle, plane).into_iter().flatten() {
            for p in clipped.p {
                scene.include(p);
            }
            scene.triangles.push(clipped);
        }
    }
    // A cut can split each input triangle in two. Keep the renderer's
    // established limit, distributing the reduction over the result.
    if scene.triangles.len() > MAX_TRIANGLES {
        scene.triangles = thin_evenly(std::mem::take(&mut scene.triangles), MAX_TRIANGLES);
        scene.reduced = true;
    }
    for segment in &source.segments {
        if let Some(clipped) = segment_clip(segment, plane) {
            scene.include(clipped.a);
            scene.include(clipped.b);
            scene.segments.push(clipped);
        }
    }
    for point in &source.points {
        if plane.distance(point.p) >= 0.0 {
            scene.include(point.p);
            scene.points.push(WorldPoint {
                p: point.p,
                node_id: point.node_id,
                selected: point.selected,
            });
        }
    }
    scene.rebuild_triangle_blocks();
    scene
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plane(axis: Axis, position: f64, keep_positive: bool) -> Plane {
        Plane {
            axis,
            position,
            keep_positive,
        }
    }

    fn triangle(p: [V3; 3]) -> WorldTriangle {
        WorldTriangle {
            p,
            normals: [[0.0, 0.0, 1.0]; 3],
            face: [0.0, 0.0, 1.0],
            plate: false,
            node_id: 42,
            selected: true,
        }
    }

    #[test]
    fn section_crosses_all_axes_and_keeps_attributes() {
        for axis in [Axis::X, Axis::Y, Axis::Z] {
            let i = axis.index();
            let j = (i + 1) % 3;
            let mut p = [[0.0; 3]; 3];
            p[0][i] = -2.0;
            p[1][i] = 2.0;
            p[2][i] = 2.0;
            p[2][j] = 4.0;
            let source = triangle(p);
            for positive in [false, true] {
                let cut = plane(axis, 1.0, positive);
                let parts: Vec<_> = triangle_clip(&source, cut).into_iter().flatten().collect();
                assert_eq!(parts.len(), if positive { 2 } else { 1 });
                assert!(parts.iter().all(|t| t.node_id == 42 && t.selected));
                assert!(
                    parts
                        .iter()
                        .flat_map(|t| t.p)
                        .all(|p| cut.distance(p) >= 0.0)
                );
                assert!(parts.iter().flat_map(|t| t.p).any(|p| p[i] == 1.0));
                assert_eq!(source.p, p);
            }
        }
    }

    #[test]
    fn section_keeps_coplanar_faces_and_avoids_boundary_duplicates() {
        let cut = plane(Axis::X, 0.0, true);
        let t = triangle([[0.0, 0.0, 0.0], [-1.0, 1.0, 0.0], [1.0, 1.0, 0.0]]);
        let parts = triangle_clip(&t, cut);
        assert!(parts[1].is_none());
        let result = parts[0].as_ref().unwrap();
        assert!(result.p.contains(&[0.0, 0.0, 0.0]));
        assert!(result.p.contains(&[0.0, 1.0, 0.0]));
        assert!(result.p.contains(&[1.0, 1.0, 0.0]));
        let coplanar = triangle([[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
        assert_eq!(
            triangle_clip(&coplanar, cut)[0].as_ref().unwrap().p,
            coplanar.p
        );
        let outside = triangle([[0.0, 0.0, 0.0], [-1.0, 1.0, 0.0], [-1.0, 0.0, 1.0]]);
        assert!(triangle_clip(&outside, cut).iter().all(Option::is_none));
    }

    #[test]
    fn section_position_is_exact_for_small_and_large_coordinates() {
        for extent in [1.0e-12, 1.0, 1.0e13] {
            let original = WorldSegment {
                a: [-extent, -extent, 0.0],
                b: [extent, extent, 0.0],
                node_id: 9,
                selected: false,
                color: Some([1, 2, 3]),
            };
            for position in [-0.5 * extent, 0.0, 0.5 * extent] {
                let cut = plane(Axis::X, position, true);
                let clipped = segment_clip(&original, cut).unwrap();
                assert_eq!(clipped.a[0], position);
                assert!((clipped.a[1] - position).abs() <= extent * 1.0e-14);
                assert_eq!(clipped.b, original.b);
                assert_eq!(clipped.color, original.color);
                assert!(valid(clipped.a));
            }
        }
    }

    #[test]
    fn section_raster_and_picking_follow_cut_and_restore() {
        let mut view = Viewport::default();
        view.scene.triangles.push(triangle([
            [-30.0, -30.0, 0.0],
            [30.0, -30.0, 0.0],
            [0.0, 30.0, 0.0],
        ]));
        let camera = Camera {
            right: [1.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            eye: [0.0, 0.0, 1.0],
            target: [0.0; 3],
            scale: 1.0,
            center: Pos2::new(50.0, 50.0),
            perspective: false,
            distance: 100.0,
        };
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0));
        let original = view.project(camera, rect, 1.0, false, 0);
        let left = Pos2::new(40.0, 60.0);
        let right = Pos2::new(60.0, 60.0);
        let original_pixels = original.image.as_ref().unwrap().pixels.clone();
        view.projected = Some(original);
        assert_eq!(view.pick(left), Some(42));
        assert_eq!(view.pick(right), Some(42));
        view.section.enabled = true;
        view.section.keep_positive = true;
        view.refresh_section();
        let cut_hash = view.projection_hash(rect, false, 1.0);
        view.projected = Some(view.project(camera, rect, 1.0, false, cut_hash));
        assert_eq!(view.pick(left), None);
        assert_eq!(view.pick(right), Some(42));
        view.section.position = 20.0;
        view.refresh_section();
        let moved_hash = view.projection_hash(rect, false, 1.0);
        assert_ne!(cut_hash, moved_hash);
        view.projected = Some(view.project(camera, rect, 1.0, false, moved_hash));
        assert_eq!(view.pick(right), None);
        view.section.enabled = false;
        view.refresh_section();
        let restored = view.project(camera, rect, 1.0, false, 0);
        assert_eq!(restored.image.as_ref().unwrap().pixels, original_pixels);
        assert!(view.section_scene.is_none());
        assert_eq!(view.scene.triangles.len(), 1);
    }

    #[test]
    fn section_preserves_full_geometry_report_and_stl_bytes() {
        let tree = Tree::single(Value::Mesh(Arc::new(Mesh {
            vertices: vec![[-2.0, -2.0, 0.0], [2.0, -2.0, 0.0], [0.0, 2.0, 0.0]],
            triangles: vec![[0, 1, 2]],
        })));
        let items = [PreviewItem {
            node_id: 17,
            tree: tree.clone(),
            selected: false,
        }];
        let mut view = Viewport::default();
        view.ensure_scene(&items);
        let report = view.scene.report.clone().unwrap();
        let bounds = view.model_box();
        let directory = std::env::temp_dir().join(format!(
            "nodes-section-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&directory).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(directory.clone());
        let before = directory.join("before.stl");
        let after = directory.join("after.stl");
        persistence::export_stl(&before, std::slice::from_ref(&tree)).unwrap();
        view.section.enabled = true;
        view.section.keep_positive = true;
        view.section.position = 3.0;
        view.refresh_section();
        assert!(view.display_scene().triangles.is_empty());
        assert_eq!(view.scene.report.as_ref(), Some(&report));
        assert_eq!(view.model_box(), bounds);
        persistence::export_stl(&after, std::slice::from_ref(&items[0].tree)).unwrap();
        assert_eq!(
            std::fs::read(before).unwrap(),
            std::fs::read(after).unwrap()
        );
    }

    #[test]
    fn section_cache_tracks_scene_generation_and_invalid_position() {
        let mut view = Viewport::default();
        view.scene.points.push(WorldPoint {
            p: [1.0, 0.0, 0.0],
            node_id: 1,
            selected: false,
        });
        view.section.enabled = true;
        view.section.keep_positive = true;
        view.refresh_section();
        assert_eq!(view.display_scene().points.len(), 1);
        view.scene.points[0].selected = true;
        view.generation += 1;
        view.refresh_section();
        assert!(view.display_scene().points[0].selected);
        view.section.position = f64::NAN;
        view.refresh_section();
        assert!(view.section_scene.is_none());
        assert_eq!(view.display_scene().points.len(), 1);
    }
}
