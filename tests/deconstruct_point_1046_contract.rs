//! Point-only regression fixtures for the staged #1046 grouped output API.
//! GH public signature: https://grasshopperdocs.com/components/grasshoppervector/deconstruct.html
//! Tree preservation here is the NODES contract, not a GH runtime oracle.
use nodes::data_tree::MatchMode;
use nodes::model::{DataType, NodeKind, Tree, Value};
use nodes::multi_port::{OutputPort, X_PORT, Y_PORT, Z_PORT, declared_outputs};
use nodes::standard_outputs::{ports, solve};

const XYZ: [OutputPort; 3] = [
    OutputPort {
        id: 1,
        label: "X",
        kind: DataType::Number,
    },
    OutputPort {
        id: 2,
        label: "Y",
        kind: DataType::Number,
    },
    OutputPort {
        id: 3,
        label: "Z",
        kind: DataType::Number,
    },
];

fn tree(entries: &[(Vec<u32>, Vec<Value>)]) -> Tree {
    Tree {
        branches: entries.iter().cloned().collect(),
    }
}

fn numbers(values: &[f64]) -> Vec<Value> {
    values.iter().copied().map(Value::Number).collect()
}

fn verify(input: &Tree, expected: &[Tree; 3]) {
    // Unary decomposition must not duplicate, truncate or reorder items in any
    // matching mode. Compare all three independent trees with literal oracles.
    for mode in [MatchMode::Shortest, MatchMode::Longest, MatchMode::Cross] {
        let result = solve(
            NodeKind::PointComponent,
            std::slice::from_ref(input),
            mode,
            None,
            &|| false,
        )
        .unwrap();
        assert_eq!(result.len(), XYZ.len());
        for ((port, output), (expected_port, expected_tree)) in
            result.iter().zip(XYZ.iter().zip(expected))
        {
            assert_eq!(port, expected_port);
            assert_eq!(output, expected_tree);
        }
    }
}

#[test]
fn point_signature_and_legacy_registry_remain_distinct() {
    assert_eq!([X_PORT, Y_PORT, Z_PORT], [1, 2, 3]);
    assert_eq!(ports(NodeKind::PointComponent), XYZ);
    // The staged grouped schema must not advertise unsupported graph routing
    // or silently repurpose the legacy scalar result.
    let legacy = declared_outputs(NodeKind::PointComponent);
    assert_eq!(
        legacy,
        [OutputPort {
            id: 0,
            label: "Result",
            kind: DataType::Number,
        }]
    );
}

#[test]
fn point_singleton_and_mixed_depth_lists_keep_coordinates_and_order() {
    verify(
        &Tree::single(Value::Point([-1.25, 0.5, 17.75])),
        &[
            Tree::single(Value::Number(-1.25)),
            Tree::single(Value::Number(0.5)),
            Tree::single(Value::Number(17.75)),
        ],
    );

    let input = tree(&[
        (vec![0], vec![Value::Point([2., -7., 19.])]),
        (
            vec![2, 3],
            vec![
                Value::Point([5., 17., -2.]),
                Value::Point([7., -11., 4.]),
                Value::Point([5., 17., -2.]),
            ],
        ),
        (vec![5], vec![]),
        (vec![9, 1, 4], vec![Value::Point([11., 13., -5.])]),
    ]);
    let expected = [
        tree(&[
            (vec![0], numbers(&[2.])),
            (vec![2, 3], numbers(&[5., 7., 5.])),
            (vec![5], vec![]),
            (vec![9, 1, 4], numbers(&[11.])),
        ]),
        tree(&[
            (vec![0], numbers(&[-7.])),
            (vec![2, 3], numbers(&[17., -11., 17.])),
            (vec![5], vec![]),
            (vec![9, 1, 4], numbers(&[13.])),
        ]),
        tree(&[
            (vec![0], numbers(&[19.])),
            (vec![2, 3], numbers(&[-2., 4., -2.])),
            (vec![5], vec![]),
            (vec![9, 1, 4], numbers(&[-5.])),
        ]),
    ];
    verify(&input, &expected);
}

#[test]
fn point_empty_tree_and_explicit_empty_branches_are_distinct() {
    verify(
        &Tree::default(),
        &[Tree::default(), Tree::default(), Tree::default()],
    );
    let empty_branches = tree(&[(vec![1], vec![]), (vec![4, 7], vec![])]);
    verify(
        &empty_branches,
        &[
            empty_branches.clone(),
            empty_branches.clone(),
            empty_branches.clone(),
        ],
    );
    // An omitted argument is not a supplied tree containing zero points.
    assert!(
        solve(
            NodeKind::PointComponent,
            &[],
            MatchMode::Longest,
            None,
            &|| false,
        )
        .is_err()
    );
}

#[test]
fn point_signed_zero_is_not_changed_and_invalid_items_fail_atomically() {
    let input = Tree::single(Value::Point([-0.0, 0.0, -0.0]));
    let result = solve(
        NodeKind::PointComponent,
        &[input],
        MatchMode::Longest,
        None,
        &|| false,
    )
    .unwrap();
    for ((_, output), expected) in result.iter().zip([-0.0_f64, 0.0, -0.0]) {
        assert_eq!(output.branches.len(), 1);
        assert_eq!(output.branches[&vec![0]].len(), 1);
        let Value::Number(value) = &output.branches[&vec![0]][0] else {
            panic!("expected Number");
        };
        assert_eq!(value.to_bits(), expected.to_bits());
    }

    for invalid in [
        Value::Number(42.),
        Value::Point([1., f64::NAN, 2.]),
        Value::Point([1., 2., f64::INFINITY]),
    ] {
        let input = tree(&[
            (vec![0], vec![Value::Point([3., 4., 5.])]),
            (vec![4, 7], vec![invalid]),
        ]);
        assert!(
            solve(
                NodeKind::PointComponent,
                &[input],
                MatchMode::Longest,
                None,
                &|| false,
            )
            .is_err()
        );
    }
}
