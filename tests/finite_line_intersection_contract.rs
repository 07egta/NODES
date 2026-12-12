//! Regression fixtures for the existing finite CurveLineLine node.
//! SPDX-License-Identifier: MIT OR Apache-2.0
use nodes::curve_nodes::run_item;
use nodes::model::{Curve, NodeKind as K, Value};
use std::sync::Arc;

type Point = [f64; 3];
type Segment = [Point; 2];

const TOL: f64 = 1. / 1024.;
const AXIS: Segment = [[0., 0., 0.], [4., 0., 0.]];

#[derive(Clone, Copy)]
enum Expected {
    Hit(Point),
    Empty,
    ParallelOrOverlap,
}

fn segment([a, b]: Segment, legacy: bool) -> Value {
    if legacy {
        Value::Curve(Arc::new(Curve {
            points: vec![a, b],
            closed: false,
            geometry: None,
        }))
    } else {
        let args = [Value::Point(a), Value::Point(b)];
        let result = run_item(K::CurveLine, &[&args[0], &args[1]], &|| false);
        result.unwrap().pop().unwrap()
    }
}

fn check(label: &str, a: &Value, b: &Value, expected: Expected) {
    let result = run_item(K::CurveLineLine, &[a, b, &Value::Number(TOL)], &|| false);
    match expected {
        Expected::Hit(want) => {
            let hits = result.unwrap_or_else(|err| panic!("{label}: {err}"));
            assert_eq!(hits.len(), 1, "{label}");
            let Value::Point(point) = &hits[0] else {
                panic!("{label}: expected point");
            };
            for (actual, expected) in point.iter().zip(want) {
                assert!(
                    actual.is_finite() && (actual - expected).abs() <= 1e-12,
                    "{label}: got {point:?}, expected {want:?}"
                );
            }
        }
        Expected::Empty => {
            let hits = result.unwrap_or_else(|err| panic!("{label}: {err}"));
            assert!(hits.is_empty(), "{label}: expected no point");
        }
        Expected::ParallelOrOverlap => {
            let err = result.expect_err(label);
            assert!(err.contains("平行"), "{label}: {err}");
            assert!(err.contains("重複"), "{label}: {err}");
        }
    }
}

// Test both supported representations, both endpoint orders, and operand
// swapping. Every expected point is derived geometrically, not by the solver.
fn fixture(label: &str, a: Segment, b: Segment, expected: Expected) {
    for a in [a, [a[1], a[0]]] {
        for b in [b, [b[1], b[0]]] {
            for legacy_a in [false, true] {
                for legacy_b in [false, true] {
                    let a = segment(a, legacy_a);
                    let b = segment(b, legacy_b);
                    check(label, &a, &b, expected);
                    check(label, &b, &a, expected);
                }
            }
        }
    }
}

fn vertical(x: f64, z: f64) -> Segment {
    [[x, -1., z], [x, 1., z]]
}

#[test]
fn isolated_crossings_in_xy_and_non_xy_planes() {
    fixture(
        "XY interior",
        AXIS,
        vertical(2., 0.),
        Expected::Hit([2., 0., 0.]),
    );
    fixture(
        "oblique plane at nonzero coordinates",
        [[-2., -6., 3.], [4., 2., 3.]],
        [[1., -2., 1.], [1., -2., 5.]],
        Expected::Hit([1., -2., 3.]),
    );
}

#[test]
fn supporting_line_intersection_is_not_a_segment_hit() {
    fixture("beyond A end", AXIS, vertical(5., 0.), Expected::Empty);
    fixture("before A start", AXIS, vertical(-1., 0.), Expected::Empty);
    fixture(
        "beyond B end",
        AXIS,
        [[2., 1., 0.], [2., 3., 0.]],
        Expected::Empty,
    );
    fixture(
        "beyond both ends",
        AXIS,
        [[5., 1., 0.], [5., 3., 0.]],
        Expected::Empty,
    );
}

#[test]
fn parallel_and_collinear_single_point_contract() {
    for (label, b) in [
        ("parallel distinct", [[0., 1., 0.], [4., 1., 0.]]),
        ("identical", AXIS),
        ("partial overlap", [[2., 0., 0.], [6., 0., 0.]]),
        ("collinear disjoint", [[5., 0., 0.], [6., 0., 0.]]),
        ("collinear endpoint touch", [[4., 0., 0.], [6., 0., 0.]]),
    ] {
        fixture(label, AXIS, b, Expected::ParallelOrOverlap);
    }
}

#[test]
fn skew_lines_use_distance_tolerance_not_projected_crossing() {
    fixture("skew separated", AXIS, vertical(2., 1.), Expected::Empty);
    fixture(
        "skew outside tolerance",
        AXIS,
        vertical(2., 2. * TOL),
        Expected::Empty,
    );
    fixture(
        "skew at tolerance",
        AXIS,
        vertical(2., TOL),
        Expected::Hit([2., 0., TOL / 2.]),
    );
    fixture(
        "skew inside tolerance",
        AXIS,
        vertical(2., TOL / 2.),
        Expected::Hit([2., 0., TOL / 4.]),
    );
}

#[test]
fn endpoint_contact_and_world_distance_clamping() {
    fixture(
        "exact start",
        AXIS,
        vertical(0., 0.),
        Expected::Hit([0., 0., 0.]),
    );
    fixture(
        "exact end",
        AXIS,
        vertical(4., 0.),
        Expected::Hit([4., 0., 0.]),
    );
    fixture(
        "both endpoints",
        AXIS,
        [[4., 0., 0.], [4., 1., 0.]],
        Expected::Hit([4., 0., 0.]),
    );
    fixture(
        "just inside",
        AXIS,
        vertical(4. - TOL / 2., 0.),
        Expected::Hit([4. - TOL / 2., 0., 0.]),
    );
    fixture(
        "just outside, tolerated midpoint",
        AXIS,
        vertical(4. + TOL / 2., 0.),
        Expected::Hit([4. + TOL / 4., 0., 0.]),
    );
    fixture(
        "at distance threshold",
        AXIS,
        vertical(4. + TOL, 0.),
        Expected::Hit([4. + TOL / 2., 0., 0.]),
    );
    fixture(
        "outside distance threshold",
        AXIS,
        vertical(4. + 2. * TOL, 0.),
        Expected::Empty,
    );
    fixture(
        "before start, tolerated midpoint",
        AXIS,
        vertical(-TOL / 2., 0.),
        Expected::Hit([-TOL / 4., 0., 0.]),
    );
    // Each supporting-line parameter is within tolerance of an endpoint,
    // but the Euclidean separation of the two clamped endpoints exceeds it.
    fixture(
        "combined endpoint residual exceeds tolerance",
        AXIS,
        [[4. + 0.75 * TOL, 0.75 * TOL, 0.], [4. + 0.75 * TOL, 1., 0.]],
        Expected::Empty,
    );
}
