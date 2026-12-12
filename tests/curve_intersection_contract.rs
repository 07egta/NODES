//! Independent analytic fixtures for legacy CCX/PCX and the future named outputs.
//! The ignored contact test is an explicit known gap, not passing compatibility.
use nodes::gh_curve_surface;
use nodes::model::{Curve, NodeKind as K, Value};
use nodes::nurbs_nodes;
use serde::Deserialize;
use std::sync::Arc;

type P = [f64; 3];

#[derive(Deserialize)]
struct Fixture {
    point_cases: Vec<PointCase>,
}

#[derive(Deserialize)]
struct PointCase {
    name: String,
    node: String,
    a: Vec<P>,
    b: Option<Vec<P>>,
    axis: Option<usize>,
    position: Option<f64>,
    points: Vec<P>,
    legacy_point_test: bool,
}

fn fixture() -> Fixture {
    serde_json::from_str(include_str!("fixtures/curve_intersection_contract.json")).unwrap()
}

fn poly(points: &[P]) -> Value {
    Value::Curve(Arc::new(Curve {
        points: points.to_vec(),
        closed: false,
        geometry: None,
    }))
}

fn points(values: Vec<Value>) -> Vec<P> {
    values
        .into_iter()
        .map(|value| match value {
            Value::Point(p) => p,
            other => panic!("expected a point, got {other:?}"),
        })
        .collect()
}

fn run(case: &PointCase) -> Vec<P> {
    let a = poly(&case.a);
    let result = match case.node.as_str() {
        "ccx" => {
            let b = poly(case.b.as_ref().unwrap());
            nurbs_nodes::run(K::ExactCurveCurve, &[&a, &b], &|| false)
        }
        "pcx" => gh_curve_surface::run_item(
            K::CurvePlaneIntersect,
            &[
                &a,
                &Value::Number(case.axis.unwrap() as f64),
                &Value::Number(case.position.unwrap()),
            ],
            &|| false,
        ),
        other => panic!("unknown fixture node: {other}"),
    };
    points(result.unwrap_or_else(|error| panic!("{}: {error}", case.name)))
}

fn assert_points(case: &PointCase) {
    let actual = run(case);
    assert_eq!(actual.len(), case.points.len(), "{}", case.name);
    for (p, q) in actual.iter().zip(&case.points) {
        for axis in 0..3 {
            assert!(
                (p[axis] - q[axis]).abs() <= 1e-6,
                "{}: {p:?} != {q:?}",
                case.name
            );
        }
    }
}

#[test]
fn legacy_point_outputs_match_independent_analytic_cases() {
    let fixture = fixture();
    let mut count = 0;
    for case in &fixture.point_cases {
        if case.legacy_point_test {
            assert_points(case);
            count += 1;
        }
    }
    assert_eq!(count, 8);
}

#[test]
fn malformed_inputs_and_cancellation_are_errors_not_empty_success() {
    let valid = poly(&[[0., 0., -2.], [0., 0., 2.]]);
    let invalid = Value::Number(0.);
    assert!(nurbs_nodes::run(K::ExactCurveCurve, &[&valid, &invalid], &|| false).is_err());
    assert!(nurbs_nodes::run(K::ExactCurveCurve, &[&valid, &valid], &|| true).is_err());
    assert!(
        gh_curve_surface::run_item(
            K::CurvePlaneIntersect,
            &[&valid, &Value::Number(3.), &Value::Number(0.)],
            &|| false,
        )
        .is_err()
    );
}

#[test]
#[ignore = "known main defect: PR #535 owns sampled plane contact handling"]
fn pending_plane_contacts_are_single_events_on_both_sides() {
    let fixture = fixture();
    let mut count = 0;
    for case in &fixture.point_cases {
        if !case.legacy_point_test {
            assert_points(case);
            count += 1;
        }
    }
    assert_eq!(count, 2);
}
