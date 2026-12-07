//! Curve Closest Point contract fixtures for #1046.
//! GH1 public component: Point / Parameter / Distance, in that order.
//! NODES keeps its current curve-first inputs and normalized evaluation clock;
//! the GH native-domain parameter is a known compatibility gap, not certified.
//! https://grasshopperdocs.com/components/grasshoppercurve/curveClosestPoint.html
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::data_tree::MatchMode;
use nodes::model::{Curve, DataType, NodeKind as K, Tree, Value};
use nodes::standard_outputs::solve;
use std::sync::Arc;

const ALIASES: [K; 2] = [K::CurveClosestPoint, K::CurveClosestParameter];

fn tree(entries: &[(Vec<u32>, Vec<Value>)]) -> Tree {
    Tree {
        branches: entries.iter().cloned().collect(),
    }
}

fn line(y: f64) -> Value {
    Value::Curve(Arc::new(Curve {
        points: vec![[0., y, 0.], [4., y, 0.]],
        closed: false,
        geometry: None,
    }))
}

fn exact_curve(geometry: CurveGeometry, closed: bool, points: Vec<[f64; 3]>) -> Value {
    Value::Curve(Arc::new(Curve {
        points,
        closed,
        geometry: Some(geometry),
    }))
}

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        actual.is_finite() && (actual - expected).abs() <= tolerance,
        "expected {expected}, got {actual}"
    );
}

fn check_branch(
    outputs: &[(nodes::multi_port::OutputPort, Tree)],
    path: &[u32],
    expected: &[([f64; 3], f64, f64)],
) {
    let schema = [
        (4, "Point", DataType::Point),
        (5, "Parameter", DataType::Number),
        (6, "Distance", DataType::Number),
    ];
    assert_eq!(outputs.len(), schema.len());
    for ((port, output), (id, name, kind)) in outputs.iter().zip(schema) {
        assert_eq!((port.id, port.label, port.kind), (id, name, kind));
        assert_eq!(output.branches[path].len(), expected.len());
    }
    for (i, &(p, t, d)) in expected.iter().enumerate() {
        let Value::Point(actual) = &outputs[0].1.branches[path][i] else {
            panic!("Point output must contain a Point");
        };
        for (&a, b) in actual.iter().zip(p) {
            near(a, b, 1e-8);
        }
        near(outputs[1].1.branches[path][i].number().unwrap(), t, 1e-8);
        near(outputs[2].1.branches[path][i].number().unwrap(), d, 1e-8);
    }
}

#[test]
fn analytic_endpoints_multiple_curves_and_empty_branches() {
    let curves = tree(&[
        (vec![2, 7], vec![line(0.)]),
        (vec![5], vec![line(10.)]),
        (vec![9], vec![]),
    ]);
    let queries = tree(&[
        (
            vec![2, 7],
            vec![
                Value::Point([-3., 4., 0.]),
                Value::Point([2., 0., 0.]),
                Value::Point([7., 0., 4.]),
            ],
        ),
        (vec![5], vec![Value::Point([1., 7., 4.])]),
        (vec![9], vec![Value::Point([0., 0., 0.])]),
    ]);
    for kind in ALIASES {
        let out = solve(
            kind,
            &[curves.clone(), queries.clone()],
            MatchMode::Longest,
            None,
            &|| false,
        )
        .unwrap();
        assert!(out.iter().all(|(_, t)| t.branches.len() == 3));
        check_branch(
            &out,
            &[2, 7],
            &[
                ([0., 0., 0.], 0., 5.),
                ([2., 0., 0.], 0.5, 0.),
                ([4., 0., 0.], 1., 5.),
            ],
        );
        check_branch(&out, &[5], &[([1., 10., 0.], 0.25, 5.)]);
        check_branch(&out, &[9], &[]);
    }
}

#[test]
fn periodic_spline_seam_and_equal_distance_candidates() {
    let controls = vec![
        [-1., -1., 0.],
        [1., -1., 0.],
        [1., 1., 0.],
        [-1., 1., 0.],
    ];
    let geometry = CurveGeometry::nurbs(NurbsCurve::uniform(controls.clone(), 1, true).unwrap());
    assert!(geometry.periodic());
    let periodic = exact_curve(geometry, true, controls.clone());
    for kind in ALIASES {
        let queries = tree(&[(
            vec![0],
            vec![Value::Point([-2., -2., 0.]), Value::Point([0., 0., 0.])],
        )]);
        let out = solve(
            kind,
            &[Tree::single(periodic.clone()), queries],
            MatchMode::Longest,
            None,
            &|| false,
        )
        .unwrap();
        assert_eq!(out.len(), 3);
        let points = &out[0].1.branches[&vec![0]];
        let parameters = &out[1].1.branches[&vec![0]];
        let distances = &out[2].1.branches[&vec![0]];
        assert_eq!((points.len(), parameters.len(), distances.len()), (2, 2, 2));
        assert_eq!(points[0], Value::Point([-1., -1., 0.]));
        let seam = parameters[0].number().unwrap();
        assert!(seam.abs() <= 1e-8 || (seam - 1.).abs() <= 1e-8);
        near(distances[0].number().unwrap(), 2_f64.sqrt(), 1e-8);

        // The center of this square has four equally good projections.
        // Public GH docs do not specify which wins. Require a consistent
        // point/parameter pair, not an invented tie-break policy.
        let candidates = [
            ([0., -1., 0.], 0.125),
            ([1., 0., 0.], 0.375),
            ([0., 1., 0.], 0.625),
            ([-1., 0., 0.], 0.875),
        ];
        let Value::Point(p) = &points[1] else {
            panic!("Point output must contain a Point");
        };
        let t = parameters[1].number().unwrap();
        assert!(candidates.iter().any(|(q, u)| {
            (t - u).abs() <= 1e-8 && p.iter().zip(q).all(|(a, b)| (a - b).abs() <= 1e-8)
        }));
        near(distances[1].number().unwrap(), 1., 1e-8);
    }

    // A true degree-two periodic B-spline, not just a closed polyline.
    // Its seam is the midpoint of the first two controls; all other
    // points have y >= -1, so (0,-1,0) is the unique closest location.
    let geometry = CurveGeometry::nurbs(NurbsCurve::uniform(controls.clone(), 2, true).unwrap());
    assert!(geometry.periodic());
    let periodic = exact_curve(geometry, true, controls);
    for kind in ALIASES {
        let out = solve(
            kind,
            &[
                Tree::single(periodic.clone()),
                Tree::single(Value::Point([0., -3., 0.])),
            ],
            MatchMode::Longest,
            None,
            &|| false,
        )
        .unwrap();
        let Value::Point(p) = &out[0].1.branches[&vec![0]][0] else {
            panic!("Point output must contain a Point");
        };
        for (&a, b) in p.iter().zip([0., -1., 0.]) {
            near(a, b, 1e-6);
        }
        let t = out[1].1.branches[&vec![0]][0].number().unwrap();
        assert!((0.0..=1.0).contains(&t));
        assert!(t <= 1e-6 || (t - 1.).abs() <= 1e-6);
        near(out[2].1.branches[&vec![0]][0].number().unwrap(), 2., 1e-8);
    }
}

#[test]
fn non_unit_native_domain_documents_normalized_clock_gap() {
    // A straight line with knots [2,2,10,10]: at x=1 the native
    // parameter is 4, while NODES Evaluate Curve accepts normalized 1/4.
    let points = vec![[0., 0., 0.], [4., 0., 0.]];
    let nurbs = NurbsCurve::new(1, points.clone(), vec![1.; 2], vec![2., 2., 10., 10.]).unwrap();
    let geometry = CurveGeometry::nurbs(nurbs);
    assert_eq!(geometry.domain(), [2., 10.]);
    let curve = Tree::single(exact_curve(geometry, false, points));
    let query = Tree::single(Value::Point([1., 3., 0.]));
    for kind in ALIASES {
        let out = solve(
            kind,
            &[curve.clone(), query.clone()],
            MatchMode::Longest,
            None,
            &|| false,
        )
        .unwrap();
        check_branch(&out, &[0], &[([1., 0., 0.], 0.25, 3.)]);
        let normalized = out[1].1.branches[&vec![0]][0].number().unwrap();
        near(2. + 8. * normalized, 4., 1e-8);
    }
}

#[test]
fn empty_trees_and_invalid_inputs_do_not_publish_partial_lanes() {
    let curve = Tree::single(line(0.));
    let query = Tree::single(Value::Point([2., 3., 0.]));
    let empty = Tree::default();
    for kind in ALIASES {
        for mode in [MatchMode::Shortest, MatchMode::Longest, MatchMode::Cross] {
            for inputs in [
                [empty.clone(), query.clone()],
                [curve.clone(), empty.clone()],
                [empty.clone(), empty.clone()],
            ] {
                let out = solve(kind, &inputs, mode, None, &|| false).unwrap();
                assert_eq!(out.len(), 3);
                assert!(out.iter().all(|(_, t)| t.item_count() == 0));
                assert_eq!(out[0].1, out[1].1);
                assert_eq!(out[1].1, out[2].1);
            }
        }
        for invalid in [
            Value::Number(1.),
            Value::Point([f64::NAN, 0., 0.]),
            Value::Point([0., f64::INFINITY, 0.]),
        ] {
            let mixed = tree(&[(vec![0], vec![Value::Point([2., 3., 0.]), invalid])]);
            assert!(
                solve(
                    kind,
                    &[curve.clone(), mixed],
                    MatchMode::Longest,
                    None,
                    &|| false,
                )
                .is_err()
            );
        }
        assert!(
            solve(
                kind,
                &[curve.clone(), query.clone()],
                MatchMode::Longest,
                None,
                &|| true,
            )
            .is_err()
        );
    }
}
