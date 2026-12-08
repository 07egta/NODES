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

fn line_with_domain(a: P3, b: P3, domain: [f64; 2]) -> Value {
    let [lo, hi] = domain;
    let curve = NurbsCurve::new(
        1,
        vec![a, b],
        vec![1.0, 1.0],
        vec![lo, lo, hi, hi],
    )
    .unwrap();
    value_from_geometry(CurveGeometry::nurbs(curve))
}

fn intersect(a: &Value, b: &Value) -> Vec<P3> {
    nurbs_nodes::run(NodeKind::ExactCurveCurve, &[a, b], &|| false)
        .unwrap()
        .into_iter()
        .map(|value| match value {
            Value::Point(point) => point,
            other => panic!("Curve-Curve must return points, got {other:?}"),
        })
        .collect()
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
fn asymmetric_non_unit_native_domains_return_the_same_point_when_reversed() {
    // The exact native-domain parameters are tA=3 and tB=2, but the current
    // node returns only the intersection point and exposes neither parameter.
    let a = line_with_domain([0.0, 0.0, 0.0], [8.0, 0.0, 0.0], [2.0, 6.0]);
    let b = line_with_domain([2.0, -6.0, 0.0], [2.0, 2.0, 0.0], [-4.0, 4.0]);

    let ab = intersect(&a, &b);
    assert_eq!(ab.len(), 1);
    near(ab[0], [2.0, 0.0, 0.0], 1e-8);

    let ba = intersect(&b, &a);
    assert_eq!(ba.len(), 1);
    near(ba[0], [2.0, 0.0, 0.0], 1e-8);
}

#[test]
fn distinct_transverse_multiple_hits_are_returned_in_curve_a_order() {
    let a = polyline(vec![
        [0.0, -2.0, 0.0],
        [2.0, 2.0, 0.0],
        [4.0, -2.0, 0.0],
    ]);
    let b = polyline(vec![[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]]);

    let hits = intersect(&a, &b);
    assert_eq!(hits.len(), 2);
    near(hits[0], [1.0, 0.0, 0.0], 1e-8);
    near(hits[1], [3.0, 0.0, 0.0], 1e-8);
}

#[test]
fn quadratic_tangency_returns_a_point_but_no_contact_classification() {
    // x(t)=t and y(t)=(t-a)^2, so the horizontal line y=0 has one
    // even-multiplicity contact at t=a, not a transverse crossing.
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
}

#[test]
fn two_parameter_visits_to_the_same_position_are_spatially_deduplicated() {
    // A traverses the same point at native parameters 0.25 and 0.75;
    // B crosses it at 0.5. The current kernel merges these two event pairs
    // because its final identity test compares only world-space positions.
    let a = polyline(vec![
        [-1.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0],
    ]);
    let b = polyline(vec![[0.0, -1.0, 0.0], [0.0, 1.0, 0.0]]);

    let hits = intersect(&a, &b);
    assert_eq!(hits.len(), 1);
    near(hits[0], [0.0, 0.0, 0.0], 1e-8);
}
