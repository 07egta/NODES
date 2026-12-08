//! Independent audit of the existing Curve-Curve intersection node contract.
//!
//! These are characterization tests for the point-only node API on main.
//! They deliberately record known information loss; they do not claim that
//! point-only results are a complete intersection-event representation.

use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::model::{Curve, NodeKind, Value};
use nodes::nurbs_nodes;
use std::sync::Arc;

type P3 = [f64; 3];

fn value_from_geometry(geometry: CurveGeometry) -> Value {
    let closed = geometry.closed().unwrap();
    let points = geometry.preview(32, &|| false).unwrap();
    Value::Curve(Arc::new(Curve {
        points,
        closed,
        geometry: Some(geometry),
    }))
}

fn polyline(points: Vec<P3>) -> Value {
    value_from_geometry(CurveGeometry::nurbs(
        NurbsCurve::polyline(points, false).unwrap(),
    ))
}

fn intersect(a: &Value, b: &Value) -> Vec<P3> {
    let points: Vec<P3> = nurbs_nodes::run(NodeKind::ExactCurveCurve, &[a, b], &|| false)
        .unwrap()
        .into_iter()
        .map(|value| match value {
            Value::Point(point) => point,
            other => panic!("Curve-Curve must return points, got {other:?}"),
        })
        .collect();
    let (Value::Curve(a), Value::Curve(b)) = (a, b) else {
        panic!("fixture must contain curves");
    };
    let raw = nodes::kernel_bridge::curve_curve(a, b, &|| false).unwrap();
    // Conversion is point-for-point, in the exact order returned by the bridge.
    assert_eq!(points, raw);
    points
}

fn near(actual: P3, expected: P3, tolerance: f64) {
    let distance = (0..3)
        .map(|axis| (actual[axis] - expected[axis]).powi(2))
        .sum::<f64>()
        .sqrt();
    assert!(
        distance <= tolerance,
        "actual {actual:?}, expected {expected:?}, tolerance {tolerance:e}"
    );
}

#[test]
fn quadratic_tangency_returns_a_point_but_no_contact_classification() {
    // x(t)=t and y(t)=(t-a)^2, so the horizontal line y=0 has one
    // even-multiplicity contact at tA=tB=a, not a transverse crossing.
    let a = 0.37_f64;
    let tangent = NurbsCurve::bezier(vec![
        [0.0, a * a, 0.0],
        [0.5, a * a - a, 0.0],
        [1.0, (1.0 - a).powi(2), 0.0],
    ])
    .unwrap();
    let curve_a = value_from_geometry(CurveGeometry::nurbs(tangent));
    let curve_b = polyline(vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]]);

    let hits = intersect(&curve_a, &curve_b);
    assert_eq!(hits.len(), 1);
    near(hits[0], [a, 0.0, 0.0], 1e-6);
}

#[test]
fn partial_collinear_overlap_is_not_returned_as_an_interval() {
    // Analytic overlap: A native t=[1/3, 2/3], B native t=[0, 1].
    // The current point-only kernel seeds the parallel pair at one endpoint.
    let a = polyline(vec![[0.0, 0.0, 0.0], [3.0, 0.0, 0.0]]);
    let b = polyline(vec![[1.0, 0.0, 0.0], [2.0, 0.0, 0.0]]);

    let hits = intersect(&a, &b);
    assert_eq!(hits.len(), 1);
    near(hits[0], [1.0, 0.0, 0.0], 1e-8);

    // Reversing the overlapping segment still does not create an interval.
    let reversed_b = polyline(vec![[2.0, 0.0, 0.0], [1.0, 0.0, 0.0]]);
    let reversed_hits = intersect(&a, &reversed_b);
    assert_eq!(reversed_hits.len(), 1);
    near(reversed_hits[0], [1.0, 0.0, 0.0], 1e-8);
}

#[test]
fn two_parameter_visits_to_the_same_position_are_spatially_deduplicated() {
    // A traverses the same point at native parameters 0.25 and 0.75;
    // B crosses it at 0.5. The current kernel merges these two event pairs
    // because its final identity test compares only world-space positions.
    let a = polyline(vec![[-1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [-1.0, 0.0, 0.0]]);
    let b = polyline(vec![[0.0, -1.0, 0.0], [0.0, 1.0, 0.0]]);

    let hits = intersect(&a, &b);
    assert_eq!(hits.len(), 1);
    near(hits[0], [0.0, 0.0, 0.0], 1e-8);
}

#[test]
fn actual_nonunit_domains_require_paired_parameters_not_sorted_lanes() {
    // Two physical intersections, but A traverses them left-to-right and
    // B right-to-left. Changing the native knot clocks changes both pairs
    // without changing either world-space intersection.
    let expected_points = [[1.0, 0.0, 0.0], [3.0, 0.0, 0.0]];
    for (a_knots, b_knots, pairs) in [
        (
            [2.0, 2.0, 4.0, 10.0, 10.0],
            [20.0, 20.0, 24.0, 24.0],
            [[3.0, 23.0], [7.0, 21.0]],
        ),
        (
            [100.0, 100.0, 104.0, 116.0, 116.0],
            [30.0, 30.0, 38.0, 38.0],
            [[102.0, 36.0], [110.0, 32.0]],
        ),
    ] {
        let a = NurbsCurve::new(
            1,
            vec![[0.0, -2.0, 0.0], [2.0, 2.0, 0.0], [4.0, -2.0, 0.0]],
            vec![1.0; 3],
            a_knots.to_vec(),
        )
        .unwrap();
        let b = NurbsCurve::new(
            1,
            vec![[4.0, 0.0, 0.0], [0.0, 0.0, 0.0]],
            vec![1.0; 2],
            b_knots.to_vec(),
        )
        .unwrap();

        // These are independently derived span midpoints / linear fractions,
        // not a nearest-point reconstruction of the returned hits.
        for ([ta, tb], expected) in pairs.into_iter().zip(expected_points) {
            near(a.point(ta).unwrap(), expected, 1e-12);
            near(b.point(tb).unwrap(), expected, 1e-12);
        }
        // Sorting tB separately would associate the wrong B point with P[0].
        assert!(pairs[0][1] > pairs[1][1]);

        let a = value_from_geometry(CurveGeometry::nurbs(a));
        let b = value_from_geometry(CurveGeometry::nurbs(b));
        let hits = intersect(&a, &b);
        assert_eq!(hits.len(), expected_points.len());
        for (actual, expected) in hits.into_iter().zip(expected_points) {
            near(actual, expected, 1e-8);
        }
    }
}

#[test]
fn single_hit_and_empty_output_preserve_bridge_cardinality() {
    let a = NurbsCurve::new(
        1,
        vec![[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        vec![1.0; 2],
        vec![2.0, 2.0, 10.0, 10.0],
    )
    .unwrap();
    near(a.point(4.0).unwrap(), [1.0, 0.0, 0.0], 1e-12);
    let a = value_from_geometry(CurveGeometry::nurbs(a));
    for (x, expected) in [(1.0, vec![[1.0, 0.0, 0.0]]), (5.0, vec![])] {
        let b = NurbsCurve::new(
            1,
            vec![[x, -2.0, 0.0], [x, 6.0, 0.0]],
            vec![1.0; 2],
            vec![-4.0, -4.0, 4.0, 4.0],
        )
        .unwrap();
        near(b.point(-2.0).unwrap(), [x, 0.0, 0.0], 1e-12);
        let b = value_from_geometry(CurveGeometry::nurbs(b));
        let hits = intersect(&a, &b);
        assert_eq!(hits.len(), expected.len());
        for (actual, expected) in hits.into_iter().zip(expected) {
            near(actual, expected, 1e-8);
        }
    }
}

#[test]
fn tilted_circle_offset_chord_and_finite_misses_match_point_projection() {
    // Radius sqrt(2), orthonormal radial directions (1,0,0), (0,3/5,4/5).
    // The chord is one unit above the center in the circle's own plane.
    // Its intersections are at the midpoints of two rational quarter spans,
    // not the seam or the cardinal points. Both parameter clocks are known.
    let r = std::f64::consts::SQRT_2;
    let circle = CurveGeometry::arc(
        [10.0, 20.0, 30.0],
        [r, 0.0, 0.0],
        [0.0, 0.6 * r, 0.8 * r],
        0.0,
        std::f64::consts::TAU,
    )
    .unwrap();
    let line = |lo, hi, y, z| {
        NurbsCurve::new(
            1,
            vec![[lo, y, z], [hi, y, z]],
            vec![1.0; 2],
            vec![2.0, 2.0, 10.0, 10.0],
        )
        .unwrap()
    };
    let chord = line(8.0, 12.0, 20.6, 30.8);
    let expected = [[9.0, 20.6, 30.8], [11.0, 20.6, 30.8]];
    for ((ta, tb), p) in [(0.375, 4.0), (0.125, 8.0)].into_iter().zip(expected) {
        near(circle.as_nurbs().unwrap().point(ta).unwrap(), p, 1e-12);
        near(chord.point(tb).unwrap(), p, 1e-12);
    }

    let a = value_from_geometry(circle);
    let b = value_from_geometry(CurveGeometry::nurbs(chord));
    for (first, second) in [(&a, &b), (&b, &a)] {
        // intersect() already compares raw node and bridge order exactly.
        // Compare the geometric set separately, without inventing a GH order.
        let mut hits = intersect(first, second);
        assert_eq!(hits.len(), expected.len());
        hits.sort_by(|a, b| a[0].total_cmp(&b[0]));
        for (actual, p) in hits.into_iter().zip(expected) {
            near(actual, p, 1e-8);
        }
    }

    // This finite segment is wholly inside the circle, although its supporting
    // infinite line meets the circle twice. The second segment is displaced
    // by 0.25 along the plane normal (0,-0.8,0.6).
    for miss in [
        line(9.5, 10.5, 20.6, 30.8),
        line(8.0, 12.0, 20.4, 30.95),
    ] {
        let b = value_from_geometry(CurveGeometry::nurbs(miss));
        assert!(intersect(&a, &b).is_empty());
        assert!(intersect(&b, &a).is_empty());
    }
}
