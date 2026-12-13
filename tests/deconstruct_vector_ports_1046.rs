//! Deconstruct Vector contract regressions for the node-local #1046 API.
//! Public component signature:
//! https://grasshopperdocs.com/components/grasshoppervector/deconstructVector.html
//! NODES currently represents vectors by Point tuples. These are independent
//! mathematical expectations, not Grasshopper runtime captures or graph routing tests.

use nodes::data_tree::MatchMode;
use nodes::model::{DataType, NodeKind, Tree, Value};
use nodes::multi_port::{OutputPort, X_PORT, Y_PORT, Z_PORT};
use nodes::standard_outputs::{ports, solve};

fn tree(entries: Vec<(Vec<u32>, Vec<Value>)>) -> Tree {
    Tree {
        branches: entries.into_iter().collect(),
    }
}

fn numbers(values: &[f64]) -> Vec<Value> {
    values.iter().copied().map(Value::Number).collect()
}

#[test]
fn deconstruct_vector_has_three_ordered_numeric_ports_and_preserves_sparse_paths() {
    let expected_ports = vec![
        OutputPort {
            id: X_PORT,
            label: "X",
            kind: DataType::Number,
        },
        OutputPort {
            id: Y_PORT,
            label: "Y",
            kind: DataType::Number,
        },
        OutputPort {
            id: Z_PORT,
            label: "Z",
            kind: DataType::Number,
        },
    ];
    assert_eq!(ports(NodeKind::VectorComponent), expected_ports);
    let input = tree(vec![
        (vec![0], vec![Value::Point([0., 0., 0.])]),
        (
            vec![2, 7],
            vec![
                Value::Point([-4., 2.5, -9.]),
                Value::Point([13., -17., 0.125]),
            ],
        ),
        (vec![5], vec![]),
        (vec![9, 1, 4], vec![Value::Point([1., -1., 8.])]),
    ]);
    let expected = [
        tree(vec![
            (vec![0], numbers(&[0.])),
            (vec![2, 7], numbers(&[-4., 13.])),
            (vec![5], vec![]),
            (vec![9, 1, 4], numbers(&[1.])),
        ]),
        tree(vec![
            (vec![0], numbers(&[0.])),
            (vec![2, 7], numbers(&[2.5, -17.])),
            (vec![5], vec![]),
            (vec![9, 1, 4], numbers(&[-1.])),
        ]),
        tree(vec![
            (vec![0], numbers(&[0.])),
            (vec![2, 7], numbers(&[-9., 0.125])),
            (vec![5], vec![]),
            (vec![9, 1, 4], numbers(&[8.])),
        ]),
    ];
    for mode in [MatchMode::Shortest, MatchMode::Longest, MatchMode::Cross] {
        let out = solve(
            NodeKind::VectorComponent,
            std::slice::from_ref(&input),
            mode,
            None,
            &|| false,
        )
        .unwrap();
        assert_eq!(out.len(), 3);
        for (axis, (port, result)) in out.iter().enumerate() {
            assert_eq!(*port, expected_ports[axis]);
            assert_eq!(*result, expected[axis]);
        }
    }
}

#[test]
fn deconstruct_vector_preserves_empty_trees_and_signed_zero() {
    for input in [
        Tree::default(),
        tree(vec![(vec![3], vec![]), (vec![8, 2], vec![])]),
    ] {
        let out = solve(
            NodeKind::VectorComponent,
            std::slice::from_ref(&input),
            MatchMode::Longest,
            None,
            &|| false,
        )
        .unwrap();
        assert_eq!(out.len(), 3);
        for (_, result) in out {
            assert_eq!(result, input);
        }
    }
    let input = Tree::single(Value::Point([-0.0, 0.0, -0.0]));
    let out = solve(
        NodeKind::VectorComponent,
        &[input],
        MatchMode::Longest,
        None,
        &|| false,
    )
    .unwrap();
    for ((_, result), expected) in out.iter().zip([-0.0_f64, 0.0, -0.0]) {
        let value = result.branches[&vec![0]][0].number().unwrap();
        assert_eq!(value.to_bits(), expected.to_bits());
    }
}

#[test]
fn deconstruct_vector_rejects_invalid_inputs_without_partial_results() {
    let valid = Tree::single(Value::Point([1., 2., 3.]));
    for invalid in [
        Value::Number(5.),
        Value::Point([f64::NAN, 2., 3.]),
        Value::Point([1., f64::INFINITY, 3.]),
        Value::Point([1., 2., f64::NEG_INFINITY]),
    ] {
        let input = tree(vec![
            (vec![0], vec![Value::Point([1., 2., 3.])]),
            (vec![7, 1], vec![invalid]),
        ]);
        assert!(
            solve(
                NodeKind::VectorComponent,
                &[input],
                MatchMode::Longest,
                None,
                &|| false,
            )
            .is_err()
        );
    }
    assert!(
        solve(
            NodeKind::VectorComponent,
            &[],
            MatchMode::Longest,
            None,
            &|| false,
        )
        .is_err()
    );
    assert!(
        solve(
            NodeKind::VectorComponent,
            &[valid.clone(), Tree::single(Value::Number(1.))],
            MatchMode::Longest,
            None,
            &|| false,
        )
        .is_err()
    );
    assert!(
        solve(
            NodeKind::VectorComponent,
            &[valid],
            MatchMode::Longest,
            None,
            &|| true,
        )
        .is_err()
    );
}
