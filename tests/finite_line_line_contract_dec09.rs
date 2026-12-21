//! Analytic regression fixtures for the existing finite CurveLineLine node.
//! Non-unique parallel/collinear cases are errors, not empty hits. For
//! tolerance contacts the output is the midpoint of the clamped witnesses,
//! not necessarily a mathematical intersection on either supporting line.
//! No infinite-line API or Grasshopper runtime parity is implied.
use nodes::curve_nodes::run_item;
use nodes::model::{Curve, NodeKind, Value};
use std::sync::Arc;

type Point = [f64; 3];
type Segment = [Point; 2];

#[derive(Clone, Copy)]
enum Expect {
    Hit(Point),
    Empty,
    NonUnique,
}

struct Case {
    name: &'static str,
    a: Segment,
    b: Segment,
    tolerance: f64,
    expected: Expect,
}

fn segment_value(s: Segment, native: bool) -> Value {
    if native {
        let [a, b] = s.map(Value::Point);
        let mut values = run_item(NodeKind::CurveLine, &[&a, &b], &|| false).unwrap();
        assert_eq!(values.len(), 1);
        values.pop().unwrap()
    } else {
        Value::Curve(Arc::new(Curve {
            points: s.to_vec(),
            closed: false,
            geometry: None,
        }))
    }
}

fn check_case(case: &Case) {
    for swap in [false, true] {
        for reverse_a in [false, true] {
            for reverse_b in [false, true] {
                let mut a = case.a;
                let mut b = case.b;
                if reverse_a {
                    a.reverse();
                }
                if reverse_b {
                    b.reverse();
                }
                if swap {
                    std::mem::swap(&mut a, &mut b);
                }
                for native_a in [false, true] {
                    for native_b in [false, true] {
                        let a = segment_value(a, native_a);
                        let b = segment_value(b, native_b);
                        let tolerance = Value::Number(case.tolerance);
                        let context = format!(
                            "{} swap={swap} rev=({reverse_a},{reverse_b}) native=({native_a},{native_b})",
                            case.name
                        );
                        let result =
                            run_item(NodeKind::CurveLineLine, &[&a, &b, &tolerance], &|| false);
                        match case.expected {
                            Expect::Hit(expected) => {
                                let hits = result.unwrap_or_else(|e| panic!("{context}: {e}"));
                                assert_eq!(hits.len(), 1, "{context}");
                                let Value::Point(p) = &hits[0] else {
                                    panic!("{context}: expected a point");
                                };
                                assert!(p.iter().all(|v| v.is_finite()), "{context}");
                                for axis in 0..3 {
                                    assert!(
                                        (p[axis] - expected[axis]).abs() <= 1e-10,
                                        "{context}: {p:?} != {expected:?}"
                                    );
                                }
                            }
                            Expect::Empty => {
                                let hits = result.unwrap_or_else(|e| panic!("{context}: {e}"));
                                assert!(hits.is_empty(), "{context}: expected no finite hit");
                            }
                            Expect::NonUnique => {
                                let Err(error) = result else {
                                    panic!("{context}: expected a non-unique error");
                                };
                                assert!(error.contains("平行または重複"), "{context}: {error}");
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn interior_crossing() {
    check_case(&Case {
        name: "perpendicular",
        a: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        b: [[1.0, -2.0, 0.0], [1.0, 2.0, 0.0]],
        tolerance: 0.000001,
        expected: Expect::Hit([1.0, 0.0, 0.0]),
    });
    check_case(&Case {
        name: "oblique_3d",
        a: [[1.0, -7.0, -1.0], [5.0, -1.0, 11.0]],
        b: [[6.0, -8.0, 5.0], [0.0, 0.0, 5.0]],
        tolerance: 0.000001,
        expected: Expect::Hit([3.0, -4.0, 5.0]),
    });
    check_case(&Case {
        name: "negative_coordinates",
        a: [[-9.0, -3.0, -2.0], [-5.0, -3.0, -2.0]],
        b: [[-8.0, -5.0, -2.0], [-8.0, -1.0, -2.0]],
        tolerance: 0.000001,
        expected: Expect::Hit([-8.0, -3.0, -2.0]),
    });
    check_case(&Case {
        name: "interior_near_start",
        a: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        b: [[0.0009765625, -1.0, 0.0], [0.0009765625, 1.0, 0.0]],
        tolerance: 0.000001,
        expected: Expect::Hit([0.0009765625, 0.0, 0.0]),
    });
}

#[test]
fn parallel_and_collinear_are_errors() {
    check_case(&Case {
        name: "parallel_disjoint",
        a: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        b: [[0.0, 1.0, 0.0], [4.0, 1.0, 0.0]],
        tolerance: 0.125,
        expected: Expect::NonUnique,
    });
    check_case(&Case {
        name: "parallel_inside_tolerance",
        a: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        b: [[0.0, 0.0625, 0.0], [4.0, 0.0625, 0.0]],
        tolerance: 0.125,
        expected: Expect::NonUnique,
    });
    check_case(&Case {
        name: "identical",
        a: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        b: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        tolerance: 0.125,
        expected: Expect::NonUnique,
    });
    check_case(&Case {
        name: "collinear_partial_overlap",
        a: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        b: [[2.0, 0.0, 0.0], [6.0, 0.0, 0.0]],
        tolerance: 0.125,
        expected: Expect::NonUnique,
    });
    check_case(&Case {
        name: "collinear_disjoint",
        a: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        b: [[5.0, 0.0, 0.0], [6.0, 0.0, 0.0]],
        tolerance: 0.125,
        expected: Expect::NonUnique,
    });
    check_case(&Case {
        name: "collinear_endpoint_only",
        a: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        b: [[4.0, 0.0, 0.0], [6.0, 0.0, 0.0]],
        tolerance: 0.125,
        expected: Expect::NonUnique,
    });
}

#[test]
fn finite_extent_not_supporting_line() {
    check_case(&Case {
        name: "extension_after_end",
        a: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        b: [[5.0, -2.0, 0.0], [5.0, 2.0, 0.0]],
        tolerance: 0.125,
        expected: Expect::Empty,
    });
    check_case(&Case {
        name: "extension_before_start",
        a: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        b: [[-1.0, -2.0, 0.0], [-1.0, 2.0, 0.0]],
        tolerance: 0.125,
        expected: Expect::Empty,
    });
    check_case(&Case {
        name: "other_extension",
        a: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        b: [[2.0, 1.0, 0.0], [2.0, 3.0, 0.0]],
        tolerance: 0.125,
        expected: Expect::Empty,
    });
    check_case(&Case {
        name: "both_extensions",
        a: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        b: [[5.0, 1.0, 0.0], [5.0, 3.0, 0.0]],
        tolerance: 0.125,
        expected: Expect::Empty,
    });
}

#[test]
fn skew_distance_boundary() {
    check_case(&Case {
        name: "skew_inside_tol",
        a: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        b: [[2.0, -2.0, 0.0625], [2.0, 2.0, 0.0625]],
        tolerance: 0.125,
        expected: Expect::Hit([2.0, 0.0, 0.03125]),
    });
    check_case(&Case {
        name: "skew_at_tol",
        a: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        b: [[2.0, -2.0, 0.125], [2.0, 2.0, 0.125]],
        tolerance: 0.125,
        expected: Expect::Hit([2.0, 0.0, 0.0625]),
    });
    check_case(&Case {
        name: "skew_outside_tol",
        a: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        b: [[2.0, -2.0, 0.25], [2.0, 2.0, 0.25]],
        tolerance: 0.125,
        expected: Expect::Empty,
    });
}

#[test]
fn endpoint_clamp_and_residual() {
    check_case(&Case {
        name: "shared_start",
        a: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        b: [[0.0, 0.0, 0.0], [0.0, 2.0, 0.0]],
        tolerance: 0.125,
        expected: Expect::Hit([0.0, 0.0, 0.0]),
    });
    check_case(&Case {
        name: "end_to_interior",
        a: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        b: [[4.0, -2.0, 0.0], [4.0, 2.0, 0.0]],
        tolerance: 0.125,
        expected: Expect::Hit([4.0, 0.0, 0.0]),
    });
    check_case(&Case {
        name: "near_endpoint_inside_tol",
        a: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        b: [[4.0625, -2.0, 0.0], [4.0625, 2.0, 0.0]],
        tolerance: 0.125,
        expected: Expect::Hit([4.03125, 0.0, 0.0]),
    });
    check_case(&Case {
        name: "near_endpoint_at_tol",
        a: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        b: [[4.125, -2.0, 0.0], [4.125, 2.0, 0.0]],
        tolerance: 0.125,
        expected: Expect::Hit([4.0625, 0.0, 0.0]),
    });
    check_case(&Case {
        name: "near_endpoint_outside_tol",
        a: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        b: [[4.25, -2.0, 0.0], [4.25, 2.0, 0.0]],
        tolerance: 0.125,
        expected: Expect::Empty,
    });
    check_case(&Case {
        name: "both_endpoints_near",
        a: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        b: [[4.0625, 0.0625, 0.0], [4.0625, 2.0, 0.0]],
        tolerance: 0.125,
        expected: Expect::Hit([4.03125, 0.03125, 0.0]),
    });
    check_case(&Case {
        name: "both_endpoint_gaps_within_but_residual_outside",
        a: [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        b: [[4.09375, 0.09375, 0.0], [4.09375, 2.0, 0.0]],
        tolerance: 0.125,
        expected: Expect::Empty,
    });
}
