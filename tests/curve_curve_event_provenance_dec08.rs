//! Analytic node-level fixtures for the current point-only CCX contract.
//! The expected parameters below are independent NURBS-domain calculations;
//! the current node intentionally has no ports that can return them.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::model::{Curve, DataType, NodeKind as K, Value};
use nodes::{multi_port, nurbs_nodes};
use std::f64::consts::PI;
use std::sync::Arc;

type P = [f64; 3];

fn exact_curve(g: CurveGeometry) -> Value {
    let closed = g.closed().unwrap();
    let points = g.preview(64, &|| false).unwrap();
    Value::Curve(Arc::new(Curve {
        points,
        closed,
        geometry: Some(g),
    }))
}

fn line(a: P, b: P) -> Value {
    exact_curve(CurveGeometry::nurbs(
        NurbsCurve::polyline(vec![a, b], false).unwrap(),
    ))
}

fn polyline(points: &[P]) -> Value {
    exact_curve(CurveGeometry::nurbs(
        NurbsCurve::polyline(points.to_vec(), false).unwrap(),
    ))
}

fn intersections(a: &Value, b: &Value) -> Vec<P> {
    nurbs_nodes::run(K::ExactCurveCurve, &[a, b], &|| false)
        .unwrap()
        .into_iter()
        .map(|value| match value {
            Value::Point(p) => p,
            other => panic!("CCX returned a non-point value: {other:?}"),
        })
        .collect()
}

fn near_point(actual: P, expected: P) {
    for axis in 0..3 {
        assert!(
            (actual[axis] - expected[axis]).abs() <= 1e-7,
            "actual {actual:?}, expected {expected:?}"
        );
    }
}

#[test]
fn ccx_returns_two_distinct_crossings_in_a_traversal_order() {
    let a = polyline(&[[-2., -1., 0.], [0., 1., 0.], [2., -1., 0.]]);
    let b = line([-3., 0., 0.], [3., 0., 0.]);

    let hits = intersections(&a, &b);
    assert_eq!(hits.len(), 2);
    near_point(hits[0], [-1., 0., 0.]);
    near_point(hits[1], [1., 0., 0.]);

    let reversed_b = line([3., 0., 0.], [-3., 0., 0.]);
    let reversed_hits = intersections(&a, &reversed_b);
    assert_eq!(reversed_hits.len(), 2);
    near_point(reversed_hits[0], [-1., 0., 0.]);
    near_point(reversed_hits[1], [1., 0., 0.]);
}

#[test]
fn ccx_returns_an_analytic_tangent_contact_as_an_untyped_point() {
    // Lower semicircle: C(t) = (cos(pi + pi*t), 1 + sin(pi + pi*t), 0).
    // It touches the x-axis at t=0.5, where the tangent is horizontal.
    let arc =
        exact_curve(CurveGeometry::arc([0., 1., 0.], [1., 0., 0.], [0., 1., 0.], PI, PI).unwrap());
    let tangent = line([-2., 0., 0.], [2., 0., 0.]);

    let hits = intersections(&arc, &tangent);
    assert_eq!(hits.len(), 1);
    near_point(hits[0], [0., 0., 0.]);
}

#[test]
fn ccx_partial_overlap_is_only_a_point_candidate_not_an_interval() {
    // A runs 0 -> 4; B runs 3 -> 1. The true overlap is x in [1, 3].
    // Its oriented parameter correspondence is A [0.25, 0.75], B [1, 0].
    // #950: the detectable linear overlap is refused, not seeded as one point.
    let a = line([0., 0., 0.], [4., 0., 0.]);
    let b = line([3., 0., 0.], [1., 0., 0.]);

    let error = nurbs_nodes::run(K::ExactCurveCurve, &[&a, &b], &|| false).unwrap_err();
    assert!(error.contains("重複"), "{error}");
}

#[test]
fn ccx_spatial_dedup_collapses_distinct_parameter_pairs_at_the_same_point() {
    // Four degree-one spans on a uniform [0, 1] native domain.
    // A(0.125) = A(0.875) = (0, 0, 0), but these are distinct visits.
    // B(0.5) is the same point, so the analytic event pairs are:
    // (tA, tB) = (0.125, 0.5) and (0.875, 0.5).
    let a_nurbs = NurbsCurve::new(
        1,
        vec![
            [-1., -1., 0.],
            [1., 1., 0.],
            [2., 2., 0.],
            [-1., 1., 0.],
            [1., -1., 0.],
        ],
        vec![1.; 5],
        vec![0., 0., 0.25, 0.5, 0.75, 1., 1.],
    )
    .unwrap();
    let b_nurbs = NurbsCurve::new(
        1,
        vec![[-2., 0., 0.], [2., 0., 0.]],
        vec![1.; 2],
        vec![0., 0., 1., 1.],
    )
    .unwrap();

    near_point(a_nurbs.point(0.125).unwrap(), [0., 0., 0.]);
    near_point(a_nurbs.point(0.875).unwrap(), [0., 0., 0.]);
    near_point(b_nurbs.point(0.5).unwrap(), [0., 0., 0.]);

    let a = exact_curve(CurveGeometry::nurbs(a_nurbs));
    let b = exact_curve(CurveGeometry::nurbs(b_nurbs));
    let hits = intersections(&a, &b);

    // The current bridge returns positions and merges the two event identities.
    assert_eq!(hits.len(), 1);
    near_point(hits[0], [0., 0., 0.]);
}

#[test]
fn ccx_native_domain_parameters_are_analytic_but_not_node_outputs() {
    // A: x=0..8 on native domain [2, 6], so x=2 has tA=3.
    // B: y=-6..2 on native domain [-4, 4], so y=0 has tB=2.
    let a_nurbs = NurbsCurve::new(
        1,
        vec![[0., 0., 0.], [8., 0., 0.]],
        vec![1.; 2],
        vec![2., 2., 6., 6.],
    )
    .unwrap();
    let b_nurbs = NurbsCurve::new(
        1,
        vec![[2., -6., 0.], [2., 2., 0.]],
        vec![1.; 2],
        vec![-4., -4., 4., 4.],
    )
    .unwrap();

    assert_eq!(a_nurbs.domain(), [2., 6.]);
    assert_eq!(b_nurbs.domain(), [-4., 4.]);
    near_point(a_nurbs.point(3.).unwrap(), [2., 0., 0.]);
    near_point(b_nurbs.point(2.).unwrap(), [2., 0., 0.]);

    let a = exact_curve(CurveGeometry::nurbs(a_nurbs));
    let b = exact_curve(CurveGeometry::nurbs(b_nurbs));
    let hits = intersections(&a, &b);
    assert_eq!(hits.len(), 1);
    near_point(hits[0], [2., 0., 0.]);

    let ports = multi_port::declared_outputs(K::ExactCurveCurve);
    let labels: Vec<_> = ports.iter().map(|port| port.label).collect();
    assert_eq!(labels, vec!["Result", "X", "Y", "Z"]);
    assert_eq!(ports[0].kind, DataType::Point);
    assert!(!labels.iter().any(|label| *label == "tA" || *label == "tB"));
}

#[test]
fn ccx_endpoint_miss_invalid_input_and_cancellation_controls() {
    let a = line([0., 0., 0.], [2., 0., 0.]);
    let endpoint = line([2., 0., 0.], [2., 2., 0.]);
    let miss = line([0., 1., 0.], [2., 1., 0.]);

    let endpoint_hits = intersections(&a, &endpoint);
    assert_eq!(endpoint_hits.len(), 1);
    near_point(endpoint_hits[0], [2., 0., 0.]);
    assert!(intersections(&a, &miss).is_empty());

    let invalid = Value::Number(0.);
    assert!(nurbs_nodes::run(K::ExactCurveCurve, &[&a, &invalid], &|| false).is_err());
    assert!(nurbs_nodes::run(K::ExactCurveCurve, &[&a, &endpoint], &|| true).is_err());
}
