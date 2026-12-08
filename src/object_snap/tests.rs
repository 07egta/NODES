use super::*;

fn view() -> SnapView {
    SnapView {
        target: [0.0; 3],
        right: [1.0, 0.0, 0.0],
        up: [0.0, 1.0, 0.0],
        eye: [0.0, 0.0, 1.0],
        center: [100.0, 100.0],
        scale: 20.0,
        perspective: None,
    }
}

fn only(kinds: &[SnapKind]) -> SnapSettings {
    let mut settings = SnapSettings {
        enabled: true,
        modes: [false; 11],
        ..SnapSettings::default()
    };
    for &kind in kinds {
        settings.modes[kind as usize] = true;
    }
    settings
}

fn segment(owner: u64, a: Point3, b: Point3) -> SnapPrimitive {
    SnapPrimitive {
        owner,
        geometry: SnapGeometry::Segment {
            a,
            b,
            endpoints: true,
            midpoint: true,
        },
    }
}

fn point(owner: u64, position: Point3) -> SnapPrimitive {
    SnapPrimitive {
        owner,
        geometry: SnapGeometry::Point {
            position,
            kind: SnapKind::Vertex,
        },
    }
}

fn triangle(owner: u64, z: f64) -> SnapPrimitive {
    SnapPrimitive {
        owner,
        geometry: SnapGeometry::Triangle([[-2.0, -2.0, z], [2.0, -2.0, z], [0.0, 2.0, z]]),
    }
}

fn close(a: Point3, b: Point3) {
    assert!(norm(sub(a, b)) < 1e-9, "{a:?} != {b:?}");
}

#[test]
fn endpoint_midpoint_near_and_reference_foot_are_distinct() {
    let index = SnapIndex::new([segment(7, [-2., 0., 0.], [2., 0., 0.])]);
    for (kind, p, reference) in [
        (SnapKind::Endpoint, [-2., 0., 0.], None),
        (SnapKind::Midpoint, [0., 0., 0.], None),
        (SnapKind::Near, [0.5, 0., 0.], None),
        (SnapKind::Perpendicular, [1., 0., 0.], Some([1., 2., 3.])),
    ] {
        let screen = view().project(p).unwrap();
        let hit = index
            .query(view(), &only(&[kind]), screen, reference, None)
            .unwrap();
        assert_eq!(hit.kind, kind);
        assert_eq!(hit.owner, Some(7));
        close(hit.position, p);
    }
    assert!(
        index
            .query(
                view(),
                &only(&[SnapKind::Perpendicular]),
                [140., 100.],
                Some([3., 1., 0.]),
                None
            )
            .is_none()
    );
}

#[test]
fn supplied_plane_grid_uses_the_same_feature_priority_and_modes() {
    let index = SnapIndex::new([segment(7, [1., 0., 0.], [2., 0., 0.])]);
    let grid = [[1., 0., 2.], [f64::NAN, 0., 0.]];
    let cursor = view().project(grid[0]).unwrap();
    let hit = index
        .query_with_grid_candidates(
            view(),
            &only(&[SnapKind::Endpoint, SnapKind::Grid]),
            cursor,
            None,
            None,
            &grid,
        )
        .unwrap();
    assert_eq!(hit.kind, SnapKind::Endpoint);
    let hit = index
        .query_with_grid_candidates(
            view(),
            &only(&[SnapKind::Grid]),
            cursor,
            None,
            None,
            &grid,
        )
        .unwrap();
    assert_eq!(hit.kind, SnapKind::Grid);
    assert_eq!(hit.position, grid[0]);
    assert!(!hit.approximate);
    assert!(
        index
            .query_with_grid_candidates(
                view(),
                &only(&[SnapKind::Center]),
                cursor,
                None,
                None,
                &grid,
            )
            .is_none()
    );
}

#[test]
fn feature_priority_is_bounded_by_logical_aperture() {
    let index = SnapIndex::new([segment(7, [-2., 0., 0.], [2., 0., 0.])]);
    let settings = only(&[SnapKind::Near, SnapKind::Endpoint]);
    let near_endpoint = index
        .query(view(), &settings, [62., 100.], None, None)
        .unwrap();
    assert_eq!(near_endpoint.kind, SnapKind::Endpoint);
    let far_endpoint = index
        .query(view(), &settings, [72., 100.], None, None)
        .unwrap();
    assert_eq!(far_endpoint.kind, SnapKind::Near);
    assert!(
        index
            .query(view(), &settings, [40., 100.], None, None)
            .is_none()
    );
    assert!(
        index
            .query(view(), &SnapSettings::default(), [60., 100.], None, None)
            .is_none()
    );
}

#[test]
fn intersection_rejects_skew_and_parallel_segments() {
    let a = segment(1, [-1., 0., 0.], [1., 0., 0.]);
    let settings = only(&[SnapKind::Intersection]);
    let q = [100., 100.];
    let b = segment(2, [0., -1., 0.], [0., 1., 0.]);
    let hit = SnapIndex::new([a, b])
        .query(view(), &settings, q, None, None)
        .unwrap();
    close(hit.position, [0.; 3]);
    let skew = segment(2, [0., -1., 0.01], [0., 1., 0.01]);
    assert!(
        SnapIndex::new([a, skew])
            .query(view(), &settings, q, None, None)
            .is_none()
    );
    let parallel = segment(2, [-0.5, 0., 0.], [0.5, 0., 0.]);
    assert!(
        SnapIndex::new([a, parallel])
            .query(view(), &settings, q, None, None)
            .is_none()
    );
    let adjacent = segment(1, [1., 0., 0.], [1., 1., 0.]);
    assert!(
        SnapIndex::new([a, adjacent])
            .query(view(), &settings, [120., 100.], None, None)
            .is_none()
    );
}

#[test]
fn true_perspective_segment_and_face_return_world_coordinates() {
    let camera = SnapView {
        perspective: Some(10.),
        ..view()
    };
    let a = [-2., 0., -2.];
    let b = [2., 0., 4.];
    let expected = lerp(a, b, 0.37);
    let cursor = camera.project(expected).unwrap();
    let index = SnapIndex::new([segment(1, a, b)]);
    let hit = index
        .query(camera, &only(&[SnapKind::Near]), cursor, None, None)
        .unwrap();
    close(hit.position, expected);

    let tri = [[-2., -2., 0.], [2., -2., 4.], [0., 2., 2.]];
    let p = add(
        tri[0],
        add(mul(sub(tri[1], tri[0]), 0.2), mul(sub(tri[2], tri[0]), 0.3)),
    );
    let index = SnapIndex::new([SnapPrimitive {
        owner: 2,
        geometry: SnapGeometry::Triangle(tri),
    }]);
    let hit = index
        .query(
            camera,
            &only(&[SnapKind::Face]),
            camera.project(p).unwrap(),
            None,
            None,
        )
        .unwrap();
    close(hit.position, p);
    assert!(camera.project([0., 0., 9.9]).is_none());
}

#[test]
fn front_face_wins_and_hidden_mesh_vertex_is_rejected() {
    let back_vertex = SnapPrimitive {
        owner: 1,
        geometry: SnapGeometry::Triangle([[0., 0., 0.], [3., 0., 0.], [0., 3., 0.]]),
    };
    let front = triangle(2, 1.);
    let index = SnapIndex::new([front, back_vertex]);
    assert!(
        index
            .query(view(), &only(&[SnapKind::Vertex]), [100., 100.], None, None)
            .is_none()
    );
    let hit = index
        .query(view(), &only(&[SnapKind::Face]), [100., 100.], None, None)
        .unwrap();
    assert_eq!(hit.owner, Some(2));
    close(hit.position, [0., 0., 1.]);
}

#[test]
fn mesh_edges_and_vertices_use_the_original_3d_positions() {
    let index = SnapIndex::new([triangle(3, 2.)]);
    let edge = index
        .query(view(), &only(&[SnapKind::Edge]), [100., 140.], None, None)
        .unwrap();
    close(edge.position, [0., -2., 2.]);
    let vertex = index
        .query(view(), &only(&[SnapKind::Vertex]), [60., 140.], None, None)
        .unwrap();
    close(vertex.position, [-2., -2., 2.]);
}

#[test]
fn circle_center_and_tangent_require_explicit_circle_and_valid_reference() {
    let circle = SnapPrimitive {
        owner: 4,
        geometry: SnapGeometry::Circle {
            center: [0.; 3],
            normal: [0., 0., 1.],
            radius: 1.,
        },
    };
    let index = SnapIndex::new([circle]);
    let hit = index
        .query(view(), &only(&[SnapKind::Center]), [100., 100.], None, None)
        .unwrap();
    close(hit.position, [0.; 3]);
    let p = [0.5, 3.0_f64.sqrt() / 2., 0.];
    let cursor = view().project(p).unwrap();
    let reference = [2., 0., 0.];
    let hit = index
        .query(
            view(),
            &only(&[SnapKind::Tangent]),
            cursor,
            Some(reference),
            None,
        )
        .unwrap();
    close(hit.position, p);
    assert!(dot(hit.position, sub(reference, hit.position)).abs() < 1e-9);
    for reference in [None, Some([0.5, 0., 0.]), Some([2., 0., 0.01])] {
        assert!(
            index
                .query(view(), &only(&[SnapKind::Tangent]), cursor, reference, None)
                .is_none()
        );
    }
}

#[test]
fn grid_uses_visible_extent_and_invalid_values_are_rejected() {
    let index = SnapIndex::new([point(1, [f64::NAN, 0., 0.])]);
    let grid = GridSnap {
        origin: [0.; 3],
        step: 1.,
        extent: Some([[-1., -1.], [1., 1.]]),
    };
    let settings = only(&[SnapKind::Grid]);
    let hit = index
        .query(view(), &settings, [121., 79.], None, Some(grid))
        .unwrap();
    assert_eq!(hit.owner, None);
    close(hit.position, [1., 1., 0.]);
    assert!(
        index
            .query(view(), &settings, [140., 60.], None, Some(grid))
            .is_none()
    );
    assert!(
        index
            .query(view(), &settings, [f64::NAN, 0.], None, Some(grid))
            .is_none()
    );
    assert!(
        index
            .query(
                view(),
                &settings,
                [100., 100.],
                None,
                Some(GridSnap { step: 0., ..grid })
            )
            .is_none()
    );
}

#[test]
fn tie_break_is_stable_even_across_bvh_partitions() {
    let mut points: Vec<_> = (10..1000).map(|i| point(i, [i as f64, 0., 0.])).collect();
    points.extend([
        point(2, [0., 0., 1.]),
        point(1, [0., 0., 1.]),
        point(0, [0., 0., -1.]),
    ]);
    let settings = only(&[SnapKind::Vertex]);
    for _ in 0..2 {
        let index = SnapIndex::new(points.iter().copied());
        let hit = index
            .query(view(), &settings, [100., 100.], None, None)
            .unwrap();
        assert_eq!(hit.owner, Some(1));
        close(hit.position, [0., 0., 1.]);
        points.reverse();
    }
}

#[test]
fn physical_dpi_conversion_does_not_change_logical_snap_aperture() {
    let index = SnapIndex::new([point(1, [0.; 3])]);
    let settings = only(&[SnapKind::Vertex]);
    for dpi in [1.0, 1.25, 2.0, 3.0] {
        let physical = [108.0 * dpi, 100.0 * dpi];
        let logical = physical.map(|p| p / dpi);
        assert!(
            index
                .query(view(), &settings, logical, None, None)
                .is_some()
        );
        let physical = [111.0 * dpi, 100.0 * dpi];
        let logical = physical.map(|p| p / dpi);
        assert!(
            index
                .query(view(), &settings, logical, None, None)
                .is_none()
        );
    }
}

#[test]
fn large_separated_scene_returns_local_vertex() {
    let index = SnapIndex::new((0..100_000).map(|i| point(i, [i as f64 * 2.0, 0., 0.])));
    let p = [123_456., 0., 0.];
    let hit = index
        .query(
            view(),
            &only(&[SnapKind::Vertex]),
            view().project(p).unwrap(),
            None,
            None,
        )
        .unwrap();
    assert_eq!(hit.owner, Some(61_728));
    close(hit.position, p);
}

fn circle(owner: u64, center: Point3, normal: Point3, radius: f64) -> SnapPrimitive {
    SnapPrimitive {
        owner,
        geometry: SnapGeometry::Circle {
            center,
            normal,
            radius,
        },
    }
}

#[test]
fn analytic_intersections_handle_circle_line_and_two_circle_planes() {
    let a = circle(1, [0.; 3], [0., 0., 1.], 1.);
    let line = segment(2, [-2., 0., 0.], [2., 0., 0.]);
    let settings = only(&[SnapKind::Intersection]);
    let p = [1., 0., 0.];
    let at = view().project(p).unwrap();
    let hit = SnapIndex::new([a, line])
        .query(view(), &settings, at, None, None)
        .unwrap();
    close(hit.position, p);

    let skew = segment(2, [-2., 0., 0.01], [2., 0., 0.01]);
    assert!(
        SnapIndex::new([a, skew])
            .query(view(), &settings, at, None, None)
            .is_none()
    );
    let b = circle(2, [1., 0., 0.], [0., 0., 1.], 1.);
    let p = [0.5, 3.0_f64.sqrt() * 0.5, 0.];
    let hit = SnapIndex::new([a, b])
        .query(view(), &settings, view().project(p).unwrap(), None, None)
        .unwrap();
    close(hit.position, p);
    let b = circle(2, [0.; 3], [0., 1., 0.], 1.);
    let p = [1., 0., 0.];
    let hit = SnapIndex::new([a, b])
        .query(view(), &settings, view().project(p).unwrap(), None, None)
        .unwrap();
    close(hit.position, p);
    let b = circle(2, [2., 0., 0.], [0., 0., 1.], 1.);
    let hit = SnapIndex::new([a, b])
        .query(view(), &settings, view().project(p).unwrap(), None, None)
        .unwrap();
    close(hit.position, p);
}

#[test]
fn circular_arc_restricts_tangents_and_intersections_to_active_interval() {
    let arc = SnapPrimitive {
        owner: 1,
        geometry: SnapGeometry::CircularArc {
            center: [0.; 3],
            normal: [0., 0., 1.],
            radius: 1.,
            start_direction: [1., 0., 0.],
            sweep: std::f64::consts::FRAC_PI_2,
        },
    };
    let settings = only(&[SnapKind::Tangent]);
    let index = SnapIndex::new([arc]);
    let reference = Some([2., 0., 0.]);
    let upper = [0.5, 3.0_f64.sqrt() * 0.5, 0.];
    let lower = [upper[0], -upper[1], 0.];
    let hit = index
        .query(
            view(),
            &settings,
            view().project(upper).unwrap(),
            reference,
            None,
        )
        .unwrap();
    close(hit.position, upper);
    assert!(
        index
            .query(
                view(),
                &settings,
                view().project(lower).unwrap(),
                reference,
                None
            )
            .is_none()
    );
    let angle = 0.31_f64;
    let p = [angle.cos(), angle.sin(), 0.];
    let hit = index
        .query(
            view(),
            &only(&[SnapKind::Near]),
            view().project(p).unwrap(),
            None,
            None,
        )
        .unwrap();
    assert!(norm(sub(hit.position, p)) < 1e-8);
    let a = segment(2, [0., -2., 0.], [0., 2., 0.]);
    let index = SnapIndex::new([arc, a]);
    let settings = only(&[SnapKind::Intersection]);
    let p = [0., -1., 0.];
    assert!(
        index
            .query(view(), &settings, view().project(p).unwrap(), None, None)
            .is_none()
    );
}

#[test]
fn preview_chords_and_surface_triangles_never_invent_exact_features() {
    let approximate = SnapPrimitive {
        owner: 1,
        geometry: SnapGeometry::PreviewSegment {
            a: [-1., 0., 0.],
            b: [1., 0., 0.],
        },
    };
    let line = segment(2, [0., -1., 0.], [0., 1., 0.]);
    let index = SnapIndex::new([approximate, line]);
    assert!(
        index
            .query(
                view(),
                &only(&[SnapKind::Intersection]),
                [100., 100.],
                None,
                None
            )
            .is_none()
    );
    let hit = SnapIndex::new([approximate])
        .query(view(), &only(&[SnapKind::Near]), [100., 100.], None, None)
        .unwrap();
    assert!(hit.approximate);
    let tri = SnapPrimitive {
        owner: 3,
        geometry: SnapGeometry::PreviewTriangle([[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]]),
    };
    let index = SnapIndex::new([tri]);
    assert!(
        index
            .query(
                view(),
                &only(&[SnapKind::Vertex, SnapKind::Edge]),
                [100., 100.],
                None,
                None
            )
            .is_none()
    );
    let hit = index
        .query(view(), &only(&[SnapKind::Face]), [110., 90.], None, None)
        .unwrap();
    assert!(hit.approximate);
}

#[test]
fn near_clip_preserves_original_segment_and_intersection() {
    let camera = SnapView {
        perspective: Some(10.0),
        ..view()
    };
    let a = [-2.0, 0.0, 0.0];
    let b = [2.0, 0.0, 10.0];
    let expected = [-1.0, 0.0, 2.5];
    let cursor = camera.project(expected).unwrap();
    for (a, b) in [(a, b), (b, a)] {
        let curve = segment(1, a, b);
        let index = SnapIndex::new([curve]);
        let hit = index
            .query(camera, &only(&[SnapKind::Near]), cursor, None, None)
            .unwrap();
        close(hit.position, expected);
        assert_eq!(hit.owner, Some(1));
        assert!(!hit.approximate);
        assert!(
            index
                .query(camera, &only(&[SnapKind::Endpoint]), cursor, None, None)
                .is_none()
        );
        let crossing = segment(2, [-1.0, -2.0, 2.5], [-1.0, 2.0, 2.5]);
        let hit = SnapIndex::new([curve, crossing])
            .query(
                camera,
                &only(&[SnapKind::Intersection]),
                cursor,
                None,
                None,
            )
            .unwrap();
        close(hit.position, expected);
    }
    let hidden = segment(3, [-1.0, 0.0, 9.5], [1.0, 0.0, 11.0]);
    assert!(
        SnapIndex::new([hidden])
            .query(camera, &only(&[SnapKind::Near]), cursor, None, None)
            .is_none()
    );
}

#[test]
fn near_clip_visible_face_still_occludes_hidden_mesh_vertex() {
    let camera = SnapView {
        perspective: Some(10.0),
        ..view()
    };
    let tri = [[-2.0, -2.0, 2.0], [2.0, -2.0, 2.0], [0.0, 2.0, 10.0]];
    let cursor = [100.0, 100.0];
    let back = SnapPrimitive {
        owner: 1,
        geometry: SnapGeometry::Triangle([[0.0, 0.0, 0.0], [3.0, 0.0, 0.0], [0.0, 3.0, 0.0]]),
    };
    for order in [[0, 1, 2], [1, 2, 0], [2, 1, 0]] {
        let face = SnapPrimitive {
            owner: 2,
            geometry: SnapGeometry::Triangle(order.map(|i| tri[i])),
        };
        let index = SnapIndex::new([back, face]);
        let hit = index
            .query(camera, &only(&[SnapKind::Face]), cursor, None, None)
            .unwrap();
        assert_eq!(hit.owner, Some(2));
        close(hit.position, [0.0, 0.0, 6.0]);
        assert!(
            index
                .query(camera, &only(&[SnapKind::Vertex]), cursor, None, None)
                .is_none()
        );
    }
    // Rendering-only faces retain approximation even after clipping.
    let preview = SnapPrimitive {
        owner: 3,
        geometry: SnapGeometry::PreviewTriangle(tri),
    };
    let hit = SnapIndex::new([preview])
        .query(camera, &only(&[SnapKind::Face]), cursor, None, None)
        .unwrap();
    assert!(hit.approximate);
    close(hit.position, [0.0, 0.0, 6.0]);
}

#[test]
fn equivalent_screen_scale_does_not_confuse_world_mm_intersections() {
    // These are model millimetres: 1 micrometre, 1 mm, 1 inch and 1 m.
    // Equal projected size must not change feature priority; world-space
    // tolerance remains an explicit millimetre value, not a pixel value.
    for mm in [0.001, 1.0, 25.4, 1000.0] {
        let scaled = |p: Point3| p.map(|v| v * mm);
        let camera = SnapView {
            scale: 20.0 / mm,
            perspective: Some(10.0 * mm),
            ..view()
        };
        let a = segment(1, scaled([-2.0, 0.0, 0.0]), scaled([2.0, 0.0, 10.0]));
        let p = scaled([-1.0, 0.0, 2.5]);
        let cursor = camera.project(p).unwrap();
        let hit = SnapIndex::new([a])
            .query(camera, &only(&[SnapKind::Near]), cursor, None, None)
            .unwrap();
        assert!(norm(sub(hit.position, p)) / mm < 1e-8);
        let crossing = segment(2, scaled([-1.0, -2.0, 2.5]), scaled([-1.0, 2.0, 2.5]));
        let hit = SnapIndex::new([a, crossing])
            .query(
                camera,
                &only(&[SnapKind::Intersection]),
                cursor,
                None,
                None,
            )
            .unwrap();
        assert!(norm(sub(hit.position, p)) / mm < 1e-8);

        // Distinct depths whose projections coincide at the screen centre.
        let horizontal = segment(3, scaled([-1.0, 0.0, 0.0]), scaled([1.0, 0.0, 0.0]));
        let vertical = segment(4, scaled([0.0, -1.0, 0.01]), scaled([0.0, 1.0, 0.01]));
        assert!(
            SnapIndex::new([horizontal, vertical])
                .query(
                    camera,
                    &only(&[SnapKind::Intersection]),
                    [100.0, 100.0],
                    None,
                    None,
                )
                .is_none()
        );
    }
}
