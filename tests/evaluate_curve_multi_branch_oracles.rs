use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::data_tree::MatchMode;
use nodes::model::{Curve, DataType, Tree, Value};
use nodes::standard_outputs::{CurveParameterSpace, solve_evaluate_curve};
use std::sync::Arc;

fn curve() -> Tree {
    let geometry = CurveGeometry::nurbs(
        NurbsCurve::new(
            2,
            vec![[0., 0., 0.], [0.5, 0., 0.], [1., 1., 0.]],
            vec![1.; 3],
            vec![2., 2., 2., 6., 6., 6.],
        )
        .unwrap(),
    );
    Tree::single(Value::Curve(Arc::new(Curve {
        // Preview is deliberately unrelated to the mathematical curve.
        points: vec![[100., 0., 0.], [101., 0., 0.]],
        closed: false,
        geometry: Some(geometry),
    })))
}

fn params(branches: &[(Vec<u32>, Vec<f64>)]) -> Tree {
    Tree {
        branches: branches
            .iter()
            .map(|(path, values)| {
                (
                    path.clone(),
                    values.iter().copied().map(Value::Number).collect(),
                )
            })
            .collect(),
    }
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() <= 1e-12, "{a} != {b}");
}

#[test]
fn sparse_paths_empty_branches_and_both_clocks_keep_three_lanes_aligned() {
    let cases = [
        (
            CurveParameterSpace::Native,
            vec![(vec![2, 7], vec![2., 4., 6.]), (vec![9], vec![])],
        ),
        (
            CurveParameterSpace::Normalized,
            vec![(vec![2, 7], vec![0., 0.5, 1.]), (vec![9], vec![])],
        ),
    ];
    for (space, parameters) in cases {
        let out = solve_evaluate_curve(
            &[curve(), params(&parameters)],
            MatchMode::Longest,
            space,
            &|| false,
        )
        .unwrap();
        assert_eq!(out.len(), 3);
        assert_eq!(
            out.iter()
                .map(|(port, _)| (port.id, port.label, port.kind))
                .collect::<Vec<_>>(),
            vec![
                (4, "Point", DataType::Point),
                (5, "Tangent", DataType::Point),
                (6, "Angle", DataType::Number),
            ]
        );
        for (_, lane) in &out {
            assert_eq!(
                lane.branches.keys().cloned().collect::<Vec<_>>(),
                vec![vec![2, 7], vec![9]]
            );
            assert!(lane.branches[&vec![9]].is_empty());
            assert_eq!(lane.branches[&vec![2, 7]].len(), 3);
        }
        for (i, s) in [0_f64, 0.5, 1.].into_iter().enumerate() {
            let expected_position = [s, s * s, 0.];
            let d = (1. + 4. * s * s).sqrt();
            let expected_tangent = [1. / d, 2. * s / d, 0.];
            for (lane, expected) in [expected_position, expected_tangent]
                .into_iter()
                .enumerate()
            {
                let Value::Point(actual) = &out[lane].1.branches[&vec![2, 7]][i] else {
                    panic!("expected point-shaped output");
                };
                for (component, expected) in actual.iter().zip(expected) {
                    close(*component, expected);
                }
            }
            close(out[2].1.branches[&vec![2, 7]][i].number().unwrap(), 0.);
        }
    }
}

#[test]
fn invalid_item_aborts_all_outputs_without_publishing_partial_lanes() {
    // The current grouped contract is atomic. In particular, an initially
    // successful position must not leak when a later parameter is invalid.
    for (space, values) in [
        (CurveParameterSpace::Native, vec![2., 4., 6.01]),
        (CurveParameterSpace::Normalized, vec![0., 0.5, 1.01]),
    ] {
        let input = params(&[(vec![2, 7], values), (vec![9], vec![])]);
        assert!(
            solve_evaluate_curve(&[curve(), input], MatchMode::Longest, space, &|| false).is_err()
        );
    }

    // A singular tangent has a valid position, but the P/T/A group must not
    // synthesize a unit tangent or silently retain a partial successful lane.
    let constant =
        CurveGeometry::nurbs(NurbsCurve::bezier(vec![[3., 4., 5.], [3., 4., 5.]]).unwrap());
    let input = Tree::single(Value::Curve(Arc::new(Curve {
        points: vec![[100., 0., 0.], [101., 0., 0.]],
        closed: false,
        geometry: Some(constant),
    })));
    for space in [CurveParameterSpace::Native, CurveParameterSpace::Normalized] {
        assert!(
            solve_evaluate_curve(
                &[input.clone(), params(&[(vec![2, 7], vec![0., 0.5])])],
                MatchMode::Longest,
                space,
                &|| false,
            )
            .is_err()
        );
    }
}
