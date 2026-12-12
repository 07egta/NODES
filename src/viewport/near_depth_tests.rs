//! Display-level fixtures for the existing near-eye projection clamp.
//! No physical near/far planes are configured by the current CPU viewport.

use super::*;

const CASES: [(f64, V3); 4] = [
    (1.0e-6, [0.0; 3]),
    (1.0, [0.0; 3]),
    (1.0e8, [0.0; 3]),
    (1.0, [1.0e9, -2.0e9, 3.0e9]),
];

fn fixture(unit: f64, target: V3, perspective: bool, accurate_depth: bool) -> Viewport {
    Viewport {
        yaw: 0.0,
        pitch: 0.0,
        span: 50.0 * unit,
        target,
        orthographic: !perspective,
        accurate_depth,
        show_grid: false,
        ..Default::default()
    }
}

fn rect() -> Rect {
    Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0))
}

// With yaw=pitch=0, eye is +X, screen right is +Y and up is +Z.
// Construct the geometry independently of Camera::project/scale_at.
fn face(target: V3, depth: f64, half: f64, node_id: u64) -> WorldTriangle {
    let p = [
        add(target, [depth, -half, half]),
        add(target, [depth, half, half]),
        add(target, [depth, 0.0, -half]),
    ];
    assert!(p.into_iter().all(valid));
    WorldTriangle {
        p,
        normals: [[1.0, 0.0, 0.0]; 3],
        face: [1.0, 0.0, 0.0],
        plate: false,
        node_id,
        selected: node_id == 1,
    }
}

fn assert_face_visible(view: &mut Viewport, expected: u64) {
    let rect = rect();
    let camera = view.camera(rect);
    view.projected = Some(view.project(camera, rect, 1.0, true, 0));
    let projection = view.projected.as_ref().unwrap();
    assert_eq!(
        view.element_at(camera.center),
        Some((expected, ElementKind::Face))
    );
    if let Some(image) = &projection.image {
        let pos = raster_position(rect, projection.raster_size, camera.center);
        let index = pos.y.floor() as usize * image.size[0] + pos.x.floor() as usize;
        assert_eq!(image.pixels[index].a(), 255);
    } else {
        assert!(!projection.raster);
    }
}

#[test]
fn near_clamp_keeps_closer_face_visible_in_either_submission_order() {
    for (unit, target) in CASES {
        for accurate_depth in [true, false] {
            for reverse in [false, true] {
                let mut view = fixture(unit, target, true, accurate_depth);
                // Both depths lie in front of the eye, inside the existing
                // 5% clamp (eye distances 4 and 1; clamp distance 5).
                view.scene.triangles = vec![
                    face(target, 96.0 * unit, unit, 2),
                    face(target, 99.0 * unit, unit, 1),
                ];
                if reverse {
                    view.scene.triangles.reverse();
                }
                assert_face_visible(&mut view, 1);
            }
        }
    }
}

#[test]
fn distant_face_is_visible_without_an_artificial_far_cutoff() {
    for (unit, target) in CASES {
        for perspective in [true, false] {
            for accurate_depth in [true, false] {
                let mut view = fixture(unit, target, perspective, accurate_depth);
                // Distance from the eye is 101 times its target distance.
                // Independently size the triangle to cover the centre pixel.
                let half = if perspective { 2020.0 } else { 20.0 } * unit;
                view.scene.triangles = vec![face(target, -10_000.0 * unit, half, 3)];
                assert_face_visible(&mut view, 3);
            }
        }
    }
}

#[test]
fn approaching_the_camera_does_not_hide_the_front_face_at_the_clamp() {
    let mut view = fixture(1.0, [0.0; 3], true, true);
    // Submit the farther face first; both have the same projected geometry
    // once the eye distance reaches the clamp for both faces.
    view.scene.triangles = vec![
        face(view.target, 46.0, 2.0, 2),
        face(view.target, 47.0, 2.0, 1),
    ];
    for span in [50.0, 25.0, 24.5, 24.0] {
        view.zoom_by(rect(), view.span / span, None);
        assert_face_visible(&mut view, 1);
    }
}

#[test]
fn depth_key_is_continuous_at_near_clamp_and_preserves_unclamped_projection() {
    let camera = fixture(1.0, [0.0; 3], true, true).camera(rect());
    // Analytic eye distance = 100 - X; near clamp = 5.
    let at = camera.key([95.0, 0.0, 0.0]);
    let outside = camera.key([95.0 - 1.0e-6, 0.0, 0.0]);
    let inside = camera.key([95.0 + 1.0e-6, 0.0, 0.0]);
    assert!((at - 0.2).abs() < 1.0e-12);
    assert!(outside < at && at < inside);
    assert!((inside - outside).abs() < 1.0e-6);
    assert!((camera.key([96.0, 0.0, 0.0]) - 0.24).abs() < 1.0e-12);
    assert_eq!(camera.key([-10_000.0, 0.0, 0.0]), 1.0 / 10_100.0);
    // The screen-space clamp is unchanged.
    assert_eq!(
        camera.project([96.0, 0.5, 0.5]),
        camera.project([99.0, 0.5, 0.5])
    );

    let parallel = fixture(1.0, [0.0; 3], false, true).camera(rect());
    assert_eq!(parallel.key([99.0, 0.0, 0.0]), 99.0);
    assert_eq!(parallel.key([-10_000.0, 0.0, 0.0]), -10_000.0);
}

#[test]
fn points_and_curves_remain_visible_at_near_and_far_depths() {
    for (unit, target) in CASES {
        for (depth, offset) in [(99.0, 0.5), (-10_000.0, 1010.0)] {
            let mut view = fixture(unit, target, true, true);
            view.scene.points.push(WorldPoint {
                p: add(target, [depth * unit, 0.0, 0.0]),
                node_id: 4,
                selected: false,
            });
            // y spans +/-20 screen points, z projects 20 points above centre.
            view.scene.segments.push(WorldSegment {
                a: add(target, [depth * unit, -offset * unit, offset * unit]),
                b: add(target, [depth * unit, offset * unit, offset * unit]),
                node_id: 5,
                selected: false,
                color: None,
            });
            let rect = rect();
            let camera = view.camera(rect);
            view.projected = Some(view.project(camera, rect, 1.0, true, 0));
            assert_eq!(
                view.element_at(camera.center),
                Some((4, ElementKind::Point))
            );
            assert_eq!(
                view.element_at(camera.center - Vec2::new(0.0, 20.0)),
                Some((5, ElementKind::Curve))
            );
        }
    }
}
