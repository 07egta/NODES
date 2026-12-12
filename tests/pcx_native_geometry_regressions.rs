//! Independent analytic regressions through the current Curve Plane node.
//!
//! The public Grasshopper PCX contract is P/t/uv:
//! https://grasshopperdocs.com/components/grasshopperintersect/curvePlane.html
//! Main's CurvePlaneIntersect returns only sampled points on an axis-aligned
//! plane. The native parameters below are independent analytic expectations,
//! checked against the input curve, NOT parameters returned by the node.
//! Neither closest-point reconstruction nor a new intersection solver is used.
//!
//! Coordination: #535 owns sampled-vertex contacts; #843 owns native root
//! isolation; #950/#1616 own output adapters; #1239 covers legacy polyline
//! cases and future event contracts. This file exercises actual rational
//! geometry input, shifted knot domains, active trims and off-grid smooth
//! contact through the unmodified public node dispatch.

use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::gh_curve_surface::run_item;
use nodes::model::{Curve, NodeKind, Value};
use std::f64::consts::{SQRT_2, TAU};
use std::sync::Arc;

type Point = [f64; 3];

// Exact lines get a tight coordinate tolerance; circle secants use a separate
// 5e-4 model-unit tolerance for the current 512-segment sampled approximation.
// Neither threshold claims a general bound for the sampling algorithm.
const LINE_TOL: f64 = 1e-10;
const CIRCLE_TOL: f64 = 5e-4;

fn near(actual: Point, expected: Point, tolerance: f64) {
    for (a, b) in actual.into_iter().zip(expected) {
        assert!(
            (a - b).abs() <= tolerance,
            "actual {actual:?}, expected {expected:?}, tolerance {tolerance:e}"
        );
    }
}

fn node_hits(
    geometry: &CurveGeometry,
    preview_segments: usize,
    axis: usize,
    position: f64,
) -> Vec<Point> {
    let curve = Value::Curve(Arc::new(Curve {
        points: geometry.preview(preview_segments, &|| false).unwrap(),
        closed: geometry.closed().unwrap(),
        geometry: Some(geometry.clone()),
    }));
    let axis_value = Value::Number(axis as f64);
    let plane_value = Value::Number(position);
    run_item(
        NodeKind::CurvePlaneIntersect,
        &[&curve, &axis_value, &plane_value],
        &|| false,
    )
    .unwrap()
    .into_iter()
    .map(|value| match value {
        Value::Point(p) => p,
        other => panic!("PCX legacy output must contain points, got {other:?}"),
    })
    .collect()
}

fn assert_case(
    geometry: &CurveGeometry,
    preview_segments: usize,
    axis: usize,
    position: f64,
    expected: &[(Point, f64)],
    tolerance: f64,
) {
    let [start, end] = geometry.domain();
    let basis = geometry.as_nurbs().unwrap();
    // Check the independent P/native-t oracle before invoking the point-only
    // node. Reversing the active interval changes traversal, not native t.
    for &(p, native_t) in expected {
        let normalized_t = (native_t - start) / (end - start);
        assert!((0. ..=1.).contains(&normalized_t));
        near(basis.point(native_t).unwrap(), p, LINE_TOL);
        near(geometry.point(normalized_t).unwrap(), p, LINE_TOL);
        assert!((p[axis] - position).abs() <= LINE_TOL);
    }

    let hits = node_hits(geometry, preview_segments, axis, position);
    assert_eq!(hits.len(), expected.len(), "unexpected hits: {hits:?}");
    for (hit, &(p, _)) in hits.into_iter().zip(expected) {
        near(hit, p, tolerance);
        assert!((hit[axis] - position).abs() <= LINE_TOL);
    }
}

#[test]
fn weighted_line_with_nonunit_clock_keeps_analytic_crossing() {
    // Rational degree one: geometric fraction = 3s / (1 + 2s).
    // At y=1, the fraction is 1/2, hence s=1/4 and native t=12,
    // not the geometric midpoint of the native interval [10,18].
    let g = CurveGeometry::nurbs(
        NurbsCurve::new(
            1,
            vec![[2., -3., 7.], [10., 5., 11.]],
            vec![1., 3.],
            vec![10., 10., 18., 18.],
        )
        .unwrap(),
    );
    let expected = [([6., 1., 9.], 12.)];
    for segments in [7, 13] {
        assert_case(&g, segments, 1, 1., &expected, LINE_TOL);
        assert_case(&g.reversed(), segments, 1, 1., &expected, LINE_TOL);
    }
}

fn translated_circle() -> CurveGeometry {
    let g = CurveGeometry::circle([11., -7., 0.], [0., 0., 1.], 5.).unwrap();
    let n = g.as_nurbs().unwrap();
    // Preserve the rational locus while shifting the native knot clock.
    let knots = n.knots().iter().map(|t| 2. + 8. * t).collect();
    CurveGeometry::nurbs(
        NurbsCurve::new(n.degree(), n.control_points(), n.weights(), knots).unwrap(),
    )
}

fn secant_oracle() -> [(Point, f64); 2] {
    // (x-11)^2+(y+7)^2=25, x=14 => y=-7 +/- 4.
    // On the first rational quarter circle, tan(theta/2)=1/2 gives
    // local s=2-sqrt(2). Normalized full-circle t=s/4, NOT theta/TAU.
    // Native knot domain is [2,10]; the other root follows by symmetry.
    let native = 2. + 2. * (2. - SQRT_2);
    [([14., -3., 0.], native), ([14., -11., 0.], 12. - native)]
}

#[test]
fn native_circle_secant_preserves_two_ordered_hits_independent_of_display_cache() {
    let g = translated_circle();
    assert_eq!(g.domain(), [2., 10.]);
    let expected = secant_oracle();
    let reversed = [expected[1], expected[0]];
    for segments in [8, 31] {
        assert_case(&g, segments, 0, 14., &expected, CIRCLE_TOL);
        assert_case(&g.reversed(), segments, 0, 14., &reversed, CIRCLE_TOL);
    }
}

#[test]
fn active_circle_trim_excludes_the_other_basis_root_in_both_directions() {
    let g = translated_circle().subcurve(0.1, 0.6).unwrap();
    let expected = [secant_oracle()[0]];
    assert_case(&g, 8, 0, 14., &expected, CIRCLE_TOL);
    assert_case(&g.reversed(), 31, 0, 14., &expected, CIRCLE_TOL);
}

#[test]
fn circle_miss_and_fully_coplanar_circle_have_no_isolated_legacy_points() {
    let g = translated_circle();
    assert_case(&g, 8, 0, 17., &[], CIRCLE_TOL);
    assert_case(&g, 8, 2, 1., &[], CIRCLE_TOL);
    // Every point lies on z=0. Empty is the current point-only policy,
    // not proof that a GH/Rhino overlap event is absent.
    assert_case(&g, 8, 2, 0., &[], CIRCLE_TOL);
}

#[test]
#[ignore = "smooth off-grid tangency requires native event integration; see #843/#1616"]
fn off_grid_smooth_circle_tangent_should_be_one_event() {
    // Rotated 3-4-5 radial axes give a radius-five circle. Its y=5
    // contact lies strictly inside the first rational span, at
    // normalized t=(sqrt(2)-1)/4, not on the 512-sample grid or a knot.
    // Sign-change-only chords miss it. This is distinct from #535's
    // sampled-vertex tangencies; do not claim this test passes on main.
    let g = CurveGeometry::arc([0.; 3], [3., 4., 0.], [-4., 3., 0.], 0., TAU).unwrap();
    let expected = [([0., 5., 0.], (SQRT_2 - 1.) / 4.)];
    assert_case(&g, 8, 1, 5., &expected, CIRCLE_TOL);
}
