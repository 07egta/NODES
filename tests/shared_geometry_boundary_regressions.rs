//! Shared geometry boundary regressions; expected values are independent of CAD solvers.
use nodes::kernel_bridge::{curve_pieces, fit_plane, limits, tol, weld};
use nodes::model::Curve;
use solidcraft_geom::{EPS, LINEAR_TOL, Plane, Vec3};

fn polyline(points: Vec<[f64; 3]>) -> Curve {
    Curve {
        points,
        ..Curve::default()
    }
}

#[test]
fn existing_length_and_display_tolerances_are_distinct() {
    assert_eq!(EPS, 1e-9);
    assert_eq!(LINEAR_TOL, tol::ABS);
    assert_eq!(tol::ABS, 1e-6);
    assert_eq!(tol::ANGLE, 1e-9);
    assert_eq!(tol::PLANAR, 1e-4);
    assert_eq!(tol::CLOSE, 1e-3);
    assert_eq!(tol::STITCH, 1e-4);
    assert_eq!(tol::chord(0.001), tol::CHORD_MIN);
    // Up to 2.5 m the chord stops at CHORD_MAX; beyond it, it follows the size again so a
    // large body's triangle count stays bounded.
    assert_eq!(tol::chord(2500.), tol::CHORD_MAX);
    assert_eq!(tol::chord(1e6), 1e6 * tol::CHORD_LARGE_FRACTION);
    assert_eq!(tol::weld(0.001), tol::ABS);
}

#[test]
fn malformed_polyline_vertices_are_not_hidden_by_short_edge_filter() {
    for invalid in [f64::NAN, f64::INFINITY, limits::MAX_COORDINATE + 1.0] {
        for p in [[invalid, 0.0, 0.0], [0.0, invalid, 0.0]] {
            let curve = polyline(vec![[0.0; 3], [1.0, 0.0, 0.0], p, p]);
            assert!(curve_pieces(&curve, &|| false).is_err());
        }
    }
}

#[test]
fn zero_and_short_edges_keep_the_existing_absolute_cutoff() {
    for length in [0.0, tol::ABS / 2.0, tol::ABS] {
        let curve = polyline(vec![[0.0; 3], [length, 0.0, 0.0]]);
        assert!(curve_pieces(&curve, &|| false).is_err());
    }
    let curve = polyline(vec![
        [0.0; 3],
        [0.0; 3],
        [2.0 * tol::ABS, 0.0, 0.0],
        [2.0 * tol::ABS, 0.0, 0.0],
    ]);
    assert_eq!(curve_pieces(&curve, &|| false).unwrap().0.len(), 1);
    let limit = limits::MAX_COORDINATE;
    let curve = polyline(vec![[limit - 1.0, 0.0, 0.0], [limit, 0.0, 0.0]]);
    assert_eq!(curve_pieces(&curve, &|| false).unwrap().0.len(), 1);
}

#[test]
fn weld_keeps_distinct_microscopic_points_and_merges_duplicates() {
    let eps = 2_f64.powi(-660);
    let points = [[0.0; 3], [3.0 * eps, 0.0, 0.0], [0.0; 3]];
    let (unique, remap) = weld(&points, eps);
    assert_eq!(unique, points[..2]);
    assert_eq!(remap, [0, 1, 0]);
    let (unique, remap) = weld(&[[0.0; 3], [eps, 0.0, 0.0]], eps);
    assert_eq!(unique, [[0.0; 3]]);
    assert_eq!(remap, [0, 0]);
}

#[test]
fn saturated_grid_coordinates_do_not_wrap_or_panic() {
    for x in [-1e20_f64, 1e20_f64] {
        let a = [x, 0.0, 0.0];
        let b = [x.next_up(), 0.0, 0.0];
        let (unique, remap) = weld(&[a, b, a], tol::ABS);
        assert_eq!(unique, [a, b]);
        assert_eq!(remap, [0, 1, 0]);
    }
}

#[test]
fn invalid_weld_tolerances_do_not_merge_any_points() {
    let points = [[0.0; 3], [0.0; 3], [1.0, 0.0, 0.0]];
    for eps in [-1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let (unique, remap) = weld(&points, eps);
        assert_eq!(unique, points);
        assert_eq!(remap, [0, 1, 2]);
    }
}

#[test]
fn nearly_parallel_axis_rejection_is_independent_of_axis_scale() {
    for scale in [1.0, 1e6, 1e12] {
        for sign in [-1.0, 1.0] {
            let x = Vec3::X;
            let y = Vec3::new(scale * sign, scale * 1e-10, 0.0);
            assert!(Plane::new(Vec3::ZERO, x, y).is_none());
            let good = Vec3::new(scale * sign, scale * 1e-5, 0.0);
            let plane = Plane::new(Vec3::ZERO, x, good).unwrap();
            assert!(plane.normal().dist(Vec3::Z) <= 1e-14);
        }
    }
    assert!(Plane::new(Vec3::ZERO, Vec3::ZERO, Vec3::Y).is_none());
    assert!(Plane::new(Vec3::ZERO, Vec3::X, Vec3::ZERO).is_none());
    assert!(Plane::new(Vec3::ZERO, Vec3::X, Vec3::Y * (EPS / 2.0)).is_none());
}

#[test]
fn plane_fit_rejects_nonfinite_hints_and_preserves_far_origin_fit() {
    let points = [
        [999_998.0, 999_998.0, 999_999.0],
        [999_999.0, 999_998.0, 999_999.0],
        [999_999.0, 999_999.0, 999_999.0],
        [999_998.0, 999_999.0, 999_999.0],
    ];
    for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(fit_plane(&points, Some([0.0, invalid, 1.0])).is_err());
        let mut bad = points;
        bad[1][1] = invalid;
        assert!(fit_plane(&bad, None).is_err());
    }
    let plane = fit_plane(&points, Some([0.0, 0.0, 1.0])).unwrap();
    assert!(plane.normal().dist(Vec3::Z) <= 1e-14);
    for p in points {
        assert!(plane.height(Vec3::from(p)).abs() <= 1e-9);
    }
}
