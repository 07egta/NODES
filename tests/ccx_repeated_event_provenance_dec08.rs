//! Characterize event-identity loss in the legacy point-only CCX node.
//! The analytic fixture has three parameter-pair events but only two unique
//! world-space points. This is a known limitation, not a passing event API.
use nodes::model::{Curve, NodeKind as K, Value};
use nodes::nurbs_nodes;
use serde::Deserialize;
use std::sync::Arc;

type P = [f64; 3];

#[derive(Deserialize)]
struct CurveFixture {
    domain: [f64; 2],
    points: Vec<P>,
}

#[derive(Deserialize)]
struct EventFixture {
    a_span: usize,
    b_span: usize,
    point: P,
    t_a: f64,
    t_b: f64,
}

#[derive(Deserialize)]
struct Fixture {
    a: CurveFixture,
    b: CurveFixture,
    events: Vec<EventFixture>,
    legacy_unique_points: Vec<P>,
}

fn fixture() -> Fixture {
    serde_json::from_str(include_str!(
        "fixtures/ccx_repeated_event_provenance_dec08.json"
    ))
    .unwrap()
}

fn polyline(points: &[P]) -> Value {
    Value::Curve(Arc::new(Curve {
        points: points.to_vec(),
        closed: false,
        geometry: None,
    }))
}

fn lerp(a: P, b: P, t: f64) -> P {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn point_values(values: Vec<Value>) -> Vec<P> {
    values
        .into_iter()
        .map(|value| match value {
            Value::Point(point) => point,
            other => panic!("expected CCX point, got {other:?}"),
        })
        .collect()
}

fn assert_points(actual: &[P], expected: &[P]) {
    assert_eq!(actual.len(), expected.len(), "{actual:?}");
    for (actual, expected) in actual.iter().zip(expected) {
        for axis in 0..3 {
            assert!(
                (actual[axis] - expected[axis]).abs() <= 1e-8,
                "{actual:?} != {expected:?}"
            );
        }
    }
}

#[test]
fn legacy_ccx_collapses_distinct_parameter_events_at_the_same_point() {
    let fixture = fixture();

    // The reference parameterizations are explicit: A(t)=(t,0,0), t in
    // [-1,1], and B uses one unit parameter interval per polyline span.
    assert_eq!(fixture.a.domain, [-1.0, 1.0]);
    assert_eq!(fixture.b.domain, [0.0, 5.0]);
    assert_eq!(fixture.events.len(), 3);
    assert_eq!(
        fixture
            .events
            .iter()
            .map(|event| (event.a_span, event.b_span, event.t_a, event.t_b))
            .collect::<Vec<_>>(),
        vec![
            (0, 0, 0.0, 0.5),
            (0, 2, 1.0, 2.5),
            (0, 4, 0.0, 4.5),
        ]
    );

    // Verify the independent event parameter pairs against both piecewise
    // linear definitions; these are oracle parameters, not NODES outputs.
    for event in &fixture.events {
        let a_local = (event.t_a - fixture.a.domain[0])
            / (fixture.a.domain[1] - fixture.a.domain[0]);
        let b_local = event.t_b - event.b_span as f64;
        let point_a = lerp(
            fixture.a.points[event.a_span],
            fixture.a.points[event.a_span + 1],
            a_local,
        );
        let point_b = lerp(
            fixture.b.points[event.b_span],
            fixture.b.points[event.b_span + 1],
            b_local,
        );
        assert_points(&[event.point], &[point_a]);
        assert_points(&[event.point], &[point_b]);
    }

    let origin_visits = fixture
        .events
        .iter()
        .filter(|event| event.point == [0.0, 0.0, 0.0])
        .count();
    assert_eq!(origin_visits, 2);

    // A point-only projection can retain the unique positions, but cannot
    // encode the two different B parameters (0.5 and 4.5) at the origin.
    let mut unique_event_points = Vec::new();
    for event in &fixture.events {
        if !unique_event_points.contains(&event.point) {
            unique_event_points.push(event.point);
        }
    }
    assert_eq!(unique_event_points, fixture.legacy_unique_points);
    assert!(fixture.events.len() > fixture.legacy_unique_points.len());

    let a = polyline(&fixture.a.points);
    let b = polyline(&fixture.b.points);
    let actual = point_values(
        nurbs_nodes::run(K::ExactCurveCurve, &[&a, &b], &|| false).unwrap(),
    );

    // This assertion records the current legacy behavior. It is not a claim
    // that two points are a complete representation of the three events.
    assert_points(&actual, &fixture.legacy_unique_points);
}
