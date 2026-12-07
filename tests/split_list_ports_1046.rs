use nodes::data_tree::MatchMode;
use nodes::model::{DataType, MAX_ITEMS, NodeKind as K, Tree, Value};
use nodes::standard_outputs::solve;

fn numbers(values: &[f64]) -> Vec<Value> {
    values.iter().copied().map(Value::Number).collect()
}

fn tree(entries: &[(Vec<u32>, Vec<Value>)]) -> Tree {
    Tree {
        branches: entries.iter().cloned().collect(),
    }
}

#[test]
fn split_list_both_ports_and_integer_boundaries() {
    let input = tree(&[(vec![0], numbers(&[8., 3., 8.]))]);
    for kind in [K::SetSplitHead, K::SetSplitTail] {
        for (index, a, b) in [
            (0., vec![], numbers(&[8., 3., 8.])),
            (1., numbers(&[8.]), numbers(&[3., 8.])),
            (2., numbers(&[8., 3.]), numbers(&[8.])),
            (3., numbers(&[8., 3., 8.]), vec![]),
            (4., numbers(&[8., 3., 8.]), vec![]),
            ((MAX_ITEMS + 1) as f64, numbers(&[8., 3., 8.]), vec![]),
            (f64::from(i32::MAX), numbers(&[8., 3., 8.]), vec![]),
        ] {
            let out = solve(
                kind,
                &[input.clone(), Tree::single(Value::Number(index))],
                MatchMode::Longest,
                None,
                &|| false,
            )
            .unwrap();
            assert_eq!(out.len(), 2);
            assert_eq!(
                (out[0].0.id, out[0].0.label, out[0].0.kind),
                (1, "A", DataType::Any)
            );
            assert_eq!(
                (out[1].0.id, out[1].0.label, out[1].0.kind),
                (2, "B", DataType::Any)
            );
            assert_eq!(out[0].1, tree(&[(vec![0], a)]));
            assert_eq!(out[1].1, tree(&[(vec![0], b)]));
        }
    }
}

#[test]
fn split_list_retains_sparse_paths_empty_sides_types_and_order() {
    let point = Value::Point([1., -2., 3.]);
    let input = tree(&[
        (
            vec![2, 4],
            vec![point.clone(), Value::Number(7.), point.clone()],
        ),
        (vec![8], vec![]),
        (vec![11, 2], numbers(&[4., 1.])),
    ]);
    let indices = tree(&[
        (vec![2, 4], numbers(&[2.])),
        (vec![8], numbers(&[0.])),
        (vec![11, 2], numbers(&[0.])),
    ]);
    for kind in [K::SetSplitHead, K::SetSplitTail] {
        let out = solve(
            kind,
            &[input.clone(), indices.clone()],
            MatchMode::Longest,
            None,
            &|| false,
        )
        .unwrap();
        assert_eq!(
            out[0].1,
            tree(&[
                (vec![2, 4], vec![point.clone(), Value::Number(7.)]),
                (vec![8], vec![]),
                (vec![11, 2], vec![]),
            ])
        );
        assert_eq!(
            out[1].1,
            tree(&[
                (vec![2, 4], vec![point.clone()]),
                (vec![8], vec![]),
                (vec![11, 2], numbers(&[4., 1.])),
            ])
        );
    }
}

#[test]
fn split_list_empty_input_and_singleton() {
    for kind in [K::SetSplitHead, K::SetSplitTail] {
        for input in [Tree::default(), tree(&[(vec![0], vec![])])] {
            let out = solve(
                kind,
                &[input, Tree::single(Value::Number(1.))],
                MatchMode::Longest,
                None,
                &|| false,
            )
            .unwrap();
            // The existing branch matcher uses the scalar index's root
            // path when the list has no paths of its own.
            let empty = tree(&[(vec![0], vec![])]);
            assert_eq!(out[0].1, empty);
            assert_eq!(out[1].1, empty);
        }
        let out = solve(
            kind,
            &[
                Tree::single(Value::Number(9.)),
                Tree::single(Value::Number(1.)),
            ],
            MatchMode::Longest,
            None,
            &|| false,
        )
        .unwrap();
        assert_eq!(out[0].1, tree(&[(vec![0], numbers(&[9.]))]));
        assert_eq!(out[1].1, tree(&[(vec![0], vec![])]));
    }
}

#[test]
fn split_list_invalid_indices_fail_atomically() {
    let input = tree(&[(vec![0], numbers(&[3., 1., 2.]))]);
    let invalid = [
        Tree::single(Value::Number(-1.)),
        Tree::single(Value::Number(f64::from(i32::MIN))),
        Tree::single(Value::Number(1.5)),
        Tree::single(Value::Number(f64::from(i32::MAX) + 1.)),
        Tree::single(Value::Number(f64::NAN)),
        Tree::single(Value::Number(f64::INFINITY)),
        Tree::single(Value::Point([1., 2., 3.])),
        tree(&[(vec![0], vec![])]),
    ];
    for kind in [K::SetSplitHead, K::SetSplitTail] {
        for index in &invalid {
            assert!(
                solve(
                    kind,
                    &[input.clone(), index.clone()],
                    MatchMode::Longest,
                    None,
                    &|| false,
                )
                .is_err()
            );
        }
        let data = tree(&[
            (vec![0], numbers(&[1., 2.])),
            (vec![1], numbers(&[3., 4.])),
        ]);
        let indices = tree(&[
            (vec![0], numbers(&[1.])),
            (vec![1], numbers(&[-1.])),
        ]);
        assert!(
            solve(kind, &[data, indices], MatchMode::Longest, None, &|| false).is_err()
        );
    }
}
