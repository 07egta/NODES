//! Camera-only navigation, framing, and selected-object pivot controls.
//! The rasterizer, selection logic and pointer routing remain in the parent.

use std::collections::BTreeSet;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

use eframe::egui::{self, Vec2};

use super::{
    Bounds, MAX_COORDINATE, MIN_EYE_DISTANCE_FRACTION, PERSPECTIVE_DISTANCE_SPANS, V3, Viewport,
    dot, sub,
};

/// The legal scene envelope is ±MAX_COORDINATE. Allow a diagonal box plus
/// framing margin and perspective depth, not just the former 1e12 span.
pub(super) const MAX_NAV_SPAN: f64 = MAX_COORDINATE * 8.0;

pub(super) fn valid_target(target: V3) -> bool {
    target
        .iter()
        .all(|v| v.is_finite() && v.abs() <= MAX_NAV_SPAN * 8.0)
}

#[derive(Clone, Copy)]
pub(super) enum SelectedCameraAction {
    Frame,
    Pivot,
}

impl Viewport {
    /// Mouse deltas are egui logical points, independent of raster DPI.
    pub(super) fn orbit_by_screen(&mut self, delta: Vec2) {
        if !delta.x.is_finite() || !delta.y.is_finite() {
            return;
        }
        self.advance_yaw(-f64::from(delta.x) * 0.008);
        // Starting in an exact Top/Bottom view must not jump on a horizontal drag.
        self.pitch = (self.pitch + f64::from(delta.y) * 0.008).clamp(-FRAC_PI_2, FRAC_PI_2);
    }

    pub(super) fn advance_yaw(&mut self, delta: f64) {
        if !delta.is_finite() {
            return;
        }
        let yaw = self.yaw + delta;
        self.yaw = if (-PI..PI).contains(&yaw) {
            yaw
        } else {
            (yaw + PI).rem_euclid(TAU) - PI
        };
    }

    /// Required span at the existing target and orientation. Reuse the same
    /// per-corner margin and near-eye guard for full and selected framing.
    pub(super) fn required_span(&self, bounds: Bounds) -> f64 {
        let (right, up, eye) = self.basis();
        let min_size = self.last_size.x.min(self.last_size.y).max(1.0);
        let width_scale = f64::from(min_size / self.last_size.x.max(1.0));
        let height_scale = f64::from(min_size / self.last_size.y.max(1.0));
        let mut span: f64 = 0.0;
        for corner in bounds.corners() {
            let p = sub(corner, self.target);
            let w = dot(p, right).abs() * 2.0;
            let h = dot(p, up).abs() * 2.0;
            let extent = (w * width_scale).max(h * height_scale) * 1.52;
            if self.orthographic {
                span = span.max(extent);
            } else {
                let depth = dot(p, eye) / PERSPECTIVE_DISTANCE_SPANS;
                span = span
                    .max(extent + depth)
                    .max(depth / (1.0 - MIN_EYE_DISTANCE_FRACTION));
            }
        }
        span
    }

    /// Only auto-expand an already framed model on a discrete view change.
    /// A deliberately zoomed-in or panned close-up must keep its inspection scale.
    pub(super) fn framed_bounds(&self) -> Option<Bounds> {
        self.scene
            .bounds
            .filter(|&bounds| self.required_span(bounds) <= self.span * (1.0 + 1.0e-12))
    }

    pub(super) fn preserve_framing(&mut self, bounds: Option<Bounds>) {
        if let Some(bounds) = bounds {
            self.span = self.span.max(self.required_span(bounds)).min(MAX_NAV_SPAN);
        }
    }

    /// Preserve the full-scene framing on aspect changes, just as on discrete
    /// view changes. Do not refit an intentional close-up or shrink the span.
    pub(super) fn resize_camera(&mut self, size: Vec2) {
        if self.last_size == size
            || !size.x.is_finite()
            || !size.y.is_finite()
            || size.x < 2.0
            || size.y < 2.0
        {
            return;
        }
        let framed = if self.first_fit || self.fit_requested {
            None
        } else {
            self.framed_bounds()
        };
        self.last_size = size;
        self.preserve_framing(framed);
        // The projection key includes the full rect and camera span.
    }

    pub(super) fn set_projection(&mut self, orthographic: bool) {
        if self.orthographic == orthographic {
            return;
        }
        let framed = self.framed_bounds();
        self.orthographic = orthographic;
        self.preserve_framing(framed);
        self.projected = None;
    }

    /// Use the actual node IDs, not the preview highlight: completed-shape
    /// mode deliberately highlights every output, even when it is not selected.
    pub(crate) fn selected_camera_controls(
        &mut self,
        ui: &mut egui::Ui,
        ids: &BTreeSet<u64>,
        current: bool,
    ) {
        let enabled = current && !ids.is_empty();
        for (label, hint, action) in [
            (
                "選択にズーム",
                "表示中の選択ノードの形状を画面に収め、回転中心にする",
                SelectedCameraAction::Frame,
            ),
            (
                "選択を中心",
                "表示中の選択ノードを回転中心にする（倍率はそのまま）",
                SelectedCameraAction::Pivot,
            ),
        ] {
            if ui
                .add_enabled(enabled, egui::Button::new(label).small())
                .on_hover_text(hint)
                .clicked()
            {
                self.selected_camera_request = Some((ids.clone(), action));
            }
        }
    }

    // Scan only on a requested camera operation, using the existing bounded
    // drawable scene. Do not rebuild geometry or change selection/picking.
    fn selected_bounds(&self, ids: &BTreeSet<u64>) -> Option<Bounds> {
        let scene = self.display_scene();
        let mut bounds: Option<Bounds> = None;
        let mut include = |p: V3| {
            if let Some(b) = &mut bounds {
                b.include(p);
            } else {
                bounds = Some(Bounds::point(p));
            }
        };
        for t in &scene.triangles {
            if ids.contains(&t.node_id) {
                for p in t.p {
                    include(p);
                }
            }
        }
        for s in &scene.segments {
            if ids.contains(&s.node_id) {
                include(s.a);
                include(s.b);
            }
        }
        for p in &scene.points {
            if ids.contains(&p.node_id) {
                include(p.p);
            }
        }
        bounds
    }

    pub(super) fn apply_selected_camera_request(&mut self, current: bool) {
        let Some((ids, action)) = self.selected_camera_request.take() else {
            return;
        };
        if !current {
            return;
        }
        let Some(bounds) = self.selected_bounds(&ids) else {
            return;
        };
        match action {
            SelectedCameraAction::Frame => {
                self.frame_selected_bounds([(bounds.min, bounds.max)]);
            }
            SelectedCameraAction::Pivot => {
                self.target = bounds.center();
                self.auto_rotate = false;
                self.projected = None;
            }
        }
    }

    /// Frame the union of current, visible selected objects' world-space bounds.
    /// The caller owns object identity, visibility, snapshot freshness and selection;
    /// call after the viewport size is known. No node IDs, selection flags or scene
    /// rebuilding are required here. Empty or malformed input is a strict no-op.
    pub(crate) fn frame_selected_bounds(
        &mut self,
        bounds: impl IntoIterator<Item = ([f64; 3], [f64; 3])>,
    ) -> bool {
        let mut combined: Option<Bounds> = None;
        for (min, max) in bounds {
            if !super::valid(min)
                || !super::valid(max)
                || min.iter().zip(max).any(|(&lo, hi)| lo > hi)
            {
                return false;
            }
            let b = combined.get_or_insert_with(|| Bounds::point(min));
            b.include(min);
            b.include(max);
        }
        let Some(bounds) = combined else {
            return false;
        };
        if !self.last_size.x.is_finite()
            || !self.last_size.y.is_finite()
            || self.last_size.x <= 0.0
            || self.last_size.y <= 0.0
        {
            return false;
        }
        self.target = bounds.center();
        let span = self.required_span(bounds);
        self.span = if span > 0.0 {
            span.clamp(1.0e-7, MAX_NAV_SPAN)
        } else {
            1.0
        };
        self.auto_rotate = false;
        self.projected = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::{PreviewItem, add, mul};
    use eframe::egui::{Pos2, Rect, Shape};
    use nodes::model::{Tree, Value};
    use std::sync::Arc;

    fn rect() -> Rect {
        Rect::from_min_size(Pos2::new(32.0, 45.0), Vec2::new(320.0, 720.0))
    }

    #[test]
    fn zoom_preserves_focal_plane_anchor_in_both_projections() {
        for orthographic in [true, false] {
            for span in [1.0e-5, 140.0, 1.0e13] {
                let mut v = Viewport {
                    orthographic,
                    span,
                    ..Default::default()
                };
                let r = rect();
                let cam = v.camera(r);
                let anchor = cam.center + Vec2::new(71.0, -85.0);
                let world = add(
                    cam.target,
                    add(
                        mul(cam.right, 71.0 / cam.scale),
                        mul(cam.up, 85.0 / cam.scale),
                    ),
                );
                v.zoom_by(r, 2.0, Some(anchor));
                assert!((v.span / span - 0.5).abs() < 1.0e-12);
                assert!(v.camera(r).project(world).distance(anchor) < 0.001);
                v.zoom_by(r, 0.5, Some(anchor));
                assert!(v.camera(r).project(world).distance(anchor) < 0.001);
            }
        }
    }

    #[test]
    fn speed_limits_and_invalid_input_are_safe() {
        let mut v = Viewport {
            zoom_speed: 2.0,
            ..Default::default()
        };
        let r = rect();
        v.zoom_by(r, 2.0, None);
        assert!((v.span - 35.0).abs() < 1.0e-12);
        v.zoom_by(r, 1.0e100, None);
        assert_eq!(v.span, 1.0e-7);
        v.zoom_by(r, 1.0e-100, None);
        assert_eq!(v.span, MAX_NAV_SPAN);
        let before = (v.target, v.span, v.yaw, v.pitch);
        for f in [f64::NAN, f64::INFINITY, 0.0, -1.0] {
            v.zoom_by(r, f, None);
        }
        v.zoom_by(r, 2.0, Some(Pos2::new(f32::NAN, 0.0)));
        v.pan_by_screen(r, Vec2::new(f32::INFINITY, 0.0));
        v.orbit_by_screen(Vec2::new(0.0, f32::NAN));
        assert_eq!((v.target, v.span, v.yaw, v.pitch), before);
    }

    #[test]
    fn logical_pan_tracks_pointer_and_preserves_pivot_depth() {
        for orthographic in [true, false] {
            let mut v = Viewport {
                orthographic,
                ..Default::default()
            };
            let r = rect();
            let pivot = v.target;
            let before = v.camera(r);
            let delta = Vec2::new(-24.0, 63.0);
            v.pan_by_screen(r, delta);
            let after = v.camera(r);
            assert!(after.project(pivot).distance(before.project(pivot) + delta) < 0.001);
            assert!(after.depth(pivot).abs() < 1.0e-10);
        }
    }

    #[test]
    fn exact_axis_views_and_pole_orbit_remain_orthonormal() {
        let mut v = Viewport::default();
        for (name, expected) in [
            ("front", [0.0, -1.0, 0.0]),
            ("back", [0.0, 1.0, 0.0]),
            ("left", [-1.0, 0.0, 0.0]),
            ("right", [1.0, 0.0, 0.0]),
            ("top", [0.0, 0.0, 1.0]),
            ("bottom", [0.0, 0.0, -1.0]),
        ] {
            v.set_view(name);
            let (_, _, eye) = v.basis();
            assert!(dot(eye, expected) > 1.0 - 1.0e-12);
        }
        v.set_view("top");
        v.orbit_by_screen(Vec2::new(120.0, 0.0));
        assert_eq!(v.pitch, FRAC_PI_2);
        for _ in 0..10_000 {
            v.orbit_by_screen(Vec2::new(211.0, -2.0));
        }
        assert!((-PI..PI).contains(&v.yaw));
        let (r, u, e) = v.basis();
        for axis in [r, u, e] {
            assert!((dot(axis, axis) - 1.0).abs() < 1.0e-12);
        }
        assert!(dot(r, u).abs().max(dot(u, e).abs()).max(dot(e, r).abs()) < 1.0e-12);
    }

    #[test]
    fn deep_framed_model_survives_projection_and_direction_changes() {
        let mut v = Viewport {
            last_size: rect().size(),
            ..Default::default()
        };
        v.set_view("front");
        let bounds = Bounds {
            min: [-10.0, -1.0e5, -15.0],
            max: [10.0, 1.0e5, 15.0],
        };
        v.scene.bounds = Some(bounds);
        v.fit_cached();
        let old = v.span;
        v.set_projection(false);
        assert!(v.span > old);
        v.set_view("right");
        let cam = v.camera(rect());
        for p in bounds.corners() {
            assert!(cam.distance - cam.depth(p) >= cam.distance * 0.05 - 1.0e-8);
            assert!(rect().contains(cam.project(p)));
        }
        v.zoom_by(rect(), 20.0, None);
        let close = v.span;
        let pivot = v.target;
        v.set_projection(true);
        assert_eq!(v.span, close);
        assert_eq!(v.target, pivot);
    }

    #[test]
    fn aspect_change_preserves_full_fit_but_not_forces_a_closeup_to_refit() {
        let tall = Vec2::new(100.0, 1000.0);
        let wide = Vec2::new(1000.0, 100.0);
        let r = Rect::from_min_size(Pos2::new(32.0, 45.0), wide);
        let bounds = Bounds {
            min: [-1.0, -2.0, -50.0],
            max: [1.0, 2.0, 50.0],
        };
        for orthographic in [true, false] {
            let mut v = Viewport {
                first_fit: false,
                orthographic,
                last_size: tall,
                ..Default::default()
            };
            v.set_view("front");
            v.scene.bounds = Some(bounds);
            v.fit_cached();
            let span = v.span;
            let pivot = v.target;
            assert!(
                bounds
                    .corners()
                    .iter()
                    .any(|&p| !r.contains(v.camera(r).project(p)))
            );

            v.resize_camera(wide);
            assert!(v.span > span);
            assert_eq!(v.target, pivot);
            for p in bounds.corners() {
                assert!(r.contains(v.camera(r).project(p)));
            }

            v.zoom_by(r, 4.0, None);
            assert!(v.framed_bounds().is_none());
            let closeup = (v.target, v.span, v.yaw, v.pitch);
            v.resize_camera(tall);
            assert_eq!((v.target, v.span, v.yaw, v.pitch), closeup);
            v.resize_camera(Vec2::new(1.0, 1.0));
            assert_eq!(v.last_size, tall);
        }
    }

    #[test]
    fn short_viewport_keeps_fitted_target_and_corners_visible() {
        let bounds = Bounds {
            min: [-1.0, -2.0, -50.0],
            max: [1.0, 2.0, 50.0],
        };
        for orthographic in [true, false] {
            for size in [
                Vec2::new(800.0, 2.0),
                Vec2::new(800.0, 8.0),
                Vec2::new(800.0, 24.0),
                Vec2::new(8.0, 800.0),
                Vec2::new(600.0, 400.0),
            ] {
                let r = Rect::from_min_size(Pos2::new(32.0, 45.0), size);
                let mut v = Viewport {
                    orthographic,
                    last_size: size,
                    ..Default::default()
                };
                v.set_view("front");
                v.scene.bounds = Some(bounds);
                v.fit_cached();
                let cam = v.camera(r);
                assert!(r.contains(cam.project(v.target)));
                for p in bounds.corners() {
                    assert!(r.contains(cam.project(p)), "{size:?}, {p:?}");
                }
            }
        }
    }

    #[test]
    fn large_model_frames_within_legal_coordinate_envelope() {
        let mut v = Viewport {
            last_size: rect().size(),
            ..Default::default()
        };
        v.scene.bounds = Some(Bounds {
            min: [-MAX_COORDINATE; 3],
            max: [MAX_COORDINATE; 3],
        });
        v.orthographic = false;
        v.fit_cached();
        assert!(v.span > 1.0e12);
        let cam = v.camera(rect());
        for p in v.scene.bounds.unwrap().corners() {
            assert!(rect().contains(cam.project(p)));
            assert!(cam.distance > cam.depth(p));
        }
    }

    fn item(id: u64, points: &[V3]) -> PreviewItem {
        PreviewItem {
            node_id: id,
            selected: true,
            tree: Tree {
                branches: [(vec![0], points.iter().copied().map(Value::Point).collect())].into(),
            },
        }
    }

    #[test]
    fn selected_fit_and_pivot_use_explicit_visible_ids() {
        let mut v = Viewport::default();
        let items = [
            item(1, &[[10000.0, 0.0, 0.0]]),
            item(2, &[[0.0, 0.0, 0.0], [0.001, 0.0, 0.0]]),
            item(3, &[[0.003, 0.0, 0.0]]),
        ];
        v.ensure_scene(&items);
        v.selected_camera_request = Some((BTreeSet::from([2, 3]), SelectedCameraAction::Frame));
        v.apply_selected_camera_request(true);
        assert!((v.target[0] - 0.0015).abs() < 1.0e-12);
        assert!(v.span < 0.01);
        let span = v.span;
        v.selected_camera_request = Some((BTreeSet::from([1]), SelectedCameraAction::Pivot));
        v.apply_selected_camera_request(true);
        assert_eq!(v.target, [10000.0, 0.0, 0.0]);
        assert_eq!(v.span, span);
        let before = v.target;
        v.selected_camera_request = Some((BTreeSet::from([99]), SelectedCameraAction::Frame));
        v.apply_selected_camera_request(true);
        assert_eq!(v.target, before);
        v.selected_camera_request = Some((BTreeSet::from([2]), SelectedCameraAction::Frame));
        v.apply_selected_camera_request(false);
        assert_eq!(v.target, before);
        assert!(v.selected_camera_request.is_none());
    }

    #[test]
    fn selected_camera_frames_only_geometry_visible_in_the_active_section() {
        let mut viewport = Viewport {
            first_fit: false,
            span: 220.,
            show_orientation_cube: false,
            ..Default::default()
        };
        viewport.set_view("top");
        let items = [
            PreviewItem {
                node_id: 7,
                selected: true,
                tree: Tree::single(Value::Curve(Arc::new(nodes::model::Curve {
                    points: vec![[-100., 0., 0.], [20., 0., 0.]],
                    closed: false,
                    geometry: None,
                }))),
            },
            item(8, &[[-80., 0., 0.]]),
        ];
        viewport.section.enabled = true;
        viewport.section.axis = crate::viewport::section_display::Axis::X;
        viewport.section.position = 0.;
        viewport.section.keep_positive = true;
        let ctx = egui::Context::default();
        let frame = |viewport: &mut Viewport| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 600.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        assert!(viewport.show(ui, &items).is_none());
                    });
                },
            );
        };
        frame(&mut viewport);
        let generation = viewport.generation;
        let shown = viewport.display_scene();
        assert!(shown.points.is_empty());
        let bounds = shown
            .bounds
            .expect("the positive piece of the curve is drawn");
        assert_eq!(bounds.min, [0., 0., 0.]);
        assert_eq!(bounds.max, [20., 0., 0.]);

        viewport.selected_camera_request =
            Some((BTreeSet::from([7, 8]), SelectedCameraAction::Frame));
        frame(&mut viewport);
        assert_eq!(
            viewport.target,
            [10., 0., 0.],
            "frame selection must ignore geometry that the active section hides"
        );
        let framed_span = viewport.span;
        let view_rect = viewport.test_viewport_rect().unwrap();
        for point in [[0., 0., 0.], [20., 0., 0.]] {
            assert!(view_rect.contains(viewport.test_project(point).unwrap()));
        }

        viewport.selected_camera_request = Some((BTreeSet::from([8]), SelectedCameraAction::Pivot));
        frame(&mut viewport);
        assert_eq!(
            viewport.target,
            [10., 0., 0.],
            "a fully clipped source must be a no-op"
        );
        assert_eq!(viewport.span, framed_span);
        assert_eq!(viewport.generation, generation);
    }

    #[test]
    fn cad_selected_bounds_frame_scale_and_separation_matrix() {
        // These are caller-supplied world AABBs, not node-selection fixtures.
        let tiny = [(
            [-0.000003, -0.000002, -0.000001],
            [0.000003, 0.000002, 0.000001],
        )];
        let huge = [([-MAX_COORDINATE; 3], [MAX_COORDINATE; 3])];
        let nearby = [
            ([10.0, 20.0, 30.0], [12.0, 24.0, 36.0]),
            ([30.0, 40.0, 50.0], [34.0, 46.0, 58.0]),
        ];
        let distant = [
            ([-8.0e13, -3.0e13, -1.0e13], [-7.0e13, -2.0e13, -0.5e13]),
            ([4.0e13, 2.0e13, 3.0e13], [5.0e13, 4.0e13, 4.0e13]),
        ];
        let translated = [(
            [1.0e9, 2.0e9, -3.0e9],
            [1.0e9 + 4.0, 2.0e9 + 6.0, -3.0e9 + 8.0],
        )];
        for (boxes, center) in [
            (tiny.as_slice(), [0.0; 3]),
            (huge.as_slice(), [0.0; 3]),
            (nearby.as_slice(), [22.0, 33.0, 44.0]),
            (distant.as_slice(), [-1.5e13, 0.5e13, 1.5e13]),
            (
                translated.as_slice(),
                [1.0e9 + 2.0, 2.0e9 + 3.0, -3.0e9 + 4.0],
            ),
        ] {
            for orthographic in [true, false] {
                for name in ["front", "right", "top", "iso"] {
                    for size in [
                        Vec2::new(240.0, 800.0),
                        Vec2::new(800.0, 240.0),
                        Vec2::new(600.0, 600.0),
                    ] {
                        let r = Rect::from_min_size(Pos2::new(32.0, 45.0), size);
                        let mut v = Viewport {
                            orthographic,
                            last_size: size,
                            ..Default::default()
                        };
                        v.set_view(name);
                        v.auto_rotate = true;
                        let orientation = (v.yaw, v.pitch);
                        assert!(v.frame_selected_bounds(boxes.iter().copied()));
                        assert_eq!(v.target, center);
                        assert!(v.span.is_finite() && v.span > 0.0);
                        assert!(!v.auto_rotate);
                        assert_eq!((v.yaw, v.pitch), orientation);
                        let camera = v.camera(r);
                        for &(min, max) in boxes {
                            for p in (Bounds { min, max }).corners() {
                                let projected = camera.project(p);
                                assert!(
                                    r.shrink(8.0).contains(projected),
                                    "{name} {orthographic} {size:?}: {p:?} -> {projected:?}"
                                );
                                if !orthographic {
                                    assert!(camera.distance > camera.depth(p));
                                }
                            }
                        }
                        if boxes == tiny.as_slice() {
                            assert!(v.span < 0.0001);
                        }
                        if boxes == huge.as_slice() || boxes == distant.as_slice() {
                            assert!(v.span > 1.0e12);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn cad_selected_bounds_empty_invalid_and_point_are_safe() {
        let mut v = Viewport {
            auto_rotate: true,
            ..Default::default()
        };
        let before = (v.target, v.span, v.yaw, v.pitch, v.auto_rotate);
        let valid_box = ([1.0; 3], [2.0; 3]);
        assert!(!v.frame_selected_bounds([]));
        for bad in [
            ([f64::NAN, 0.0, 0.0], [2.0; 3]),
            ([0.0; 3], [f64::INFINITY; 3]),
            ([3.0; 3], [2.0; 3]),
            ([0.0; 3], [MAX_COORDINATE * 2.0; 3]),
        ] {
            assert!(!v.frame_selected_bounds([valid_box, bad]));
            assert_eq!((v.target, v.span, v.yaw, v.pitch, v.auto_rotate), before);
        }
        assert_eq!((v.target, v.span, v.yaw, v.pitch, v.auto_rotate), before);
        let point = [5.0, -6.0, 7.0];
        assert!(v.frame_selected_bounds([(point, point)]));
        assert_eq!(v.target, point);
        assert_eq!(v.span, 1.0);
    }

    #[test]
    fn cad_selected_bounds_does_not_replace_the_cached_preview_scene() {
        let mut v = Viewport::default();
        let items = [item(1, &[[5000.0, 0.0, 0.0]])];
        v.ensure_scene(&items);
        let builds = v.cache_work.scene_builds;
        let generation = v.generation;
        let scene_center = v.scene.bounds.unwrap().center();
        assert!(v.frame_selected_bounds([([10.0; 3], [20.0; 3])]));
        assert_eq!(v.target, [15.0; 3]);
        assert_eq!(v.scene.bounds.unwrap().center(), scene_center);
        assert_eq!(v.generation, generation);
        assert_eq!(v.cache_work.scene_builds, builds);
    }

    fn find_label(shape: &Shape, label: &str) -> Option<Pos2> {
        match shape {
            Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
            Shape::Vec(shapes) => shapes.iter().find_map(|s| find_label(s, label)),
            _ => None,
        }
    }

    #[test]
    fn selected_fit_button_reframes_without_rebuilding_geometry() {
        let ctx = egui::Context::default();
        let mut v = Viewport {
            show_grid: false,
            ..Default::default()
        };
        let items = Arc::new(vec![
            item(1, &[[5000.0, 0.0, 0.0]]),
            item(2, &[[10.0, 0.0, 0.0], [20.0, 0.0, 0.0]]),
        ]);
        let ids = BTreeSet::from([2]);
        let frame = |v: &mut Viewport, events: Vec<egui::Event>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.horizontal_wrapped(|ui| v.selected_camera_controls(ui, &ids, true));
                        v.show_shared(ui, &items);
                    });
                },
            )
        };
        let out = frame(&mut v, vec![]);
        let builds = v.cache_work.scene_builds;
        let pos = out
            .shapes
            .iter()
            .find_map(|s| find_label(&s.shape, "選択にズーム"))
            .expect("selected framing button");
        let _ = frame(&mut v, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            let _ = frame(
                &mut v,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        assert_eq!(v.target, [15.0, 0.0, 0.0]);
        assert!(v.span < 30.0);
        assert_eq!(v.cache_work.scene_builds, builds);
    }

    // These exercise the existing preview-ID camera path, not native CAD object
    // selection (which is not wired to the viewport on main).
    #[test]
    fn selected_frame_extreme_and_distant_bounds_projection_matrix() {
        let tiny = Bounds {
            min: [-2.0e-6, -3.0e-6, -4.0e-6],
            max: [2.0e-6, 3.0e-6, 4.0e-6],
        };
        let huge = Bounds {
            min: [-8.0e13, -7.0e13, -6.0e13],
            max: [8.0e13, 7.0e13, 6.0e13],
        };
        let left = Bounds {
            min: [-5.0e8, -20.0, -30.0],
            max: [-5.0e8 + 100.0, 20.0, 30.0],
        };
        let right = Bounds {
            min: [5.0e8 - 100.0, -30.0, -40.0],
            max: [5.0e8, 30.0, 40.0],
        };
        let union = Bounds {
            min: [-5.0e8, -30.0, -40.0],
            max: [5.0e8, 30.0, 40.0],
        };
        let cases = [
            ("tiny", vec![tiny], tiny),
            ("huge", vec![huge], huge),
            ("distant pair", vec![left, right], union),
        ];
        for (name, boxes, expected) in cases {
            let mut items = vec![item(99, &[[9.9e13, 9.9e13, 9.9e13]])];
            let mut ids = BTreeSet::new();
            for (index, bounds) in boxes.iter().enumerate() {
                let id = index as u64 + 1;
                items.push(item(id, &bounds.corners()));
                ids.insert(id);
            }

            for orthographic in [true, false] {
                for direction in ["front", "right", "top", "iso"] {
                    for size in [Vec2::new(320.0, 720.0), Vec2::new(960.0, 340.0)] {
                        let rect = Rect::from_min_size(Pos2::new(32.0, 45.0), size);
                        let mut v = Viewport {
                            orthographic,
                            last_size: size,
                            ..Default::default()
                        };
                        v.set_view(direction);
                        v.ensure_scene(&items);
                        let before = (v.yaw, v.pitch, v.orthographic, v.generation);
                        let builds = v.cache_work.scene_builds;
                        let actual = v.selected_bounds(&ids).expect("selected bounds");
                        assert_eq!(actual.min, expected.min, "{name}");
                        assert_eq!(actual.max, expected.max, "{name}");

                        v.auto_rotate = true;
                        v.selected_camera_request =
                            Some((ids.clone(), SelectedCameraAction::Frame));
                        v.apply_selected_camera_request(true);
                        assert_eq!(v.target, expected.center(), "{name}");
                        assert!(v.span.is_finite() && v.span > 0.0, "{name}");
                        assert!(!v.auto_rotate);
                        assert_eq!((v.yaw, v.pitch, v.orthographic, v.generation), before);
                        assert_eq!(v.cache_work.scene_builds, builds);
                        assert!(v.selected_camera_request.is_none());
                        let cam = v.camera(rect);
                        for p in expected.corners() {
                            let screen = cam.project(p);
                            assert!(
                                rect.shrink(8.0).contains(screen),
                                "{name}, {direction}, ortho={orthographic}: {p:?} -> {screen:?}"
                            );
                            if !orthographic {
                                assert!(
                                    cam.distance - cam.depth(p) >= cam.distance * 0.049,
                                    "{name}: corner behind near-eye guard"
                                );
                            }
                        }
                        if name == "tiny" {
                            assert!(
                                expected
                                    .corners()
                                    .iter()
                                    .any(|&p| cam.project(p).distance(cam.center) > 60.0),
                                "tiny geometry did not become inspectable"
                            );
                        }
                        let fitted = (v.target, v.span);
                        v.selected_camera_request =
                            Some((ids.clone(), SelectedCameraAction::Frame));
                        v.apply_selected_camera_request(true);
                        assert_eq!((v.target, v.span), fitted);
                    }
                }
            }
        }
    }

    #[test]
    fn selected_frame_unions_retained_mesh_curve_and_point_without_highlight() {
        use nodes::model::{Curve, Mesh};

        let items = [
            PreviewItem {
                node_id: 1,
                tree: Tree::single(Value::Mesh(Arc::new(Mesh {
                    vertices: vec![[-12.0, 0.0, 1.0], [4.0, 0.0, 1.0], [0.0, 6.0, 1.0]],
                    triangles: vec![[0, 1, 2]],
                }))),
                selected: false,
            },
            PreviewItem {
                node_id: 2,
                tree: Tree::single(Value::Curve(Arc::new(Curve {
                    points: vec![[1.0, -10.0, -2.0], [8.0, 3.0, 5.0]],
                    closed: false,
                    geometry: None,
                }))),
                selected: false,
            },
            PreviewItem {
                node_id: 3,
                tree: Tree::single(Value::Point([0.0, 0.0, 12.0])),
                selected: false,
            },
            item(99, &[[1000.0, 1000.0, 1000.0]]),
        ];
        let mut v = Viewport {
            last_size: rect().size(),
            ..Default::default()
        };
        v.ensure_scene(&items);
        let ids = BTreeSet::from([1, 2, 3, 404]);
        let bounds = v.selected_bounds(&ids).expect("mixed retained geometry");
        assert_eq!(bounds.min, [-12.0, -10.0, -2.0]);
        assert_eq!(bounds.max, [8.0, 6.0, 12.0]);
        v.selected_camera_request = Some((ids, SelectedCameraAction::Frame));
        v.apply_selected_camera_request(true);
        assert_eq!(v.target, [-2.0, -2.0, 5.0]);
        for p in bounds.corners() {
            assert!(rect().shrink(8.0).contains(v.camera(rect()).project(p)));
        }
    }

    #[test]
    fn selected_frame_empty_stale_and_unavailable_snapshot_are_noops() {
        let mut v = Viewport {
            target: [12.0, -4.0, 8.0],
            span: 321.0,
            auto_rotate: true,
            ..Default::default()
        };
        v.ensure_scene(&[item(1, &[[0.0; 3], [20.0; 3]])]);
        let before = (
            v.target,
            v.span,
            v.yaw,
            v.pitch,
            v.auto_rotate,
            v.generation,
        );
        for (ids, current) in [
            (BTreeSet::new(), true),
            (BTreeSet::from([99]), true),
            (BTreeSet::from([1]), false),
        ] {
            v.selected_camera_request = Some((ids, SelectedCameraAction::Frame));
            v.apply_selected_camera_request(current);
            assert_eq!(
                (
                    v.target,
                    v.span,
                    v.yaw,
                    v.pitch,
                    v.auto_rotate,
                    v.generation
                ),
                before
            );
            assert!(v.selected_camera_request.is_none());
        }
    }
}
