//! Direct public adapters must enforce the same contracts as graph evaluation.
use nodes::data_tree::{self, ItemMatches, MatchMode};
use nodes::data_tree_nodes::{run_list, run_tree};
use nodes::engine::Evaluator;
use nodes::model::{Graph, MAX_ITEMS, MAX_TOTAL_WEIGHT, NodeKind, Tree, Value};
use nodes::persistence::{Project, decode_project};

fn values(input: &[f64]) -> Vec<Value> {
    input.iter().copied().map(Value::Number).collect()
}

#[test]
fn direct_integer_settings_reject_negative_fractional_and_nonfinite_values() {
    let list = values(&[10., 20.]);
    for invalid in [-1., 0.5, 1.999999999, f64::NAN, f64::INFINITY] {
        let count = values(&[invalid]);
        for kind in [NodeKind::RepeatData, NodeKind::DuplicateData] {
            assert!(
                run_list(kind, &[&list, &count], MAX_ITEMS, MAX_TOTAL_WEIGHT, &|| {
                    false
                })
                .is_err()
            );
            // Empty data must not hide a malformed control value.
            assert!(
                run_list(kind, &[&[], &count], MAX_ITEMS, MAX_TOTAL_WEIGHT, &|| false).is_err()
            );
        }
    }
    let wrap = values(&[1.]);
    let invalid_index = values(&[-0.5]);
    assert!(
        run_list(
            NodeKind::CullIndex,
            &[&list, &invalid_index, &wrap],
            MAX_ITEMS,
            MAX_TOTAL_WEIGHT,
            &|| false
        )
        .is_err()
    );
}

#[test]
fn direct_tree_adapters_validate_paths_and_scalar_settings() {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::PartitionList, [0., 0.]).unwrap();
    let node = graph.node(id).unwrap();
    for invalid in [-1., 0., 1.5, f64::NAN, f64::INFINITY] {
        let inputs = [
            Tree::single(Value::Number(1.)),
            Tree::single(Value::Number(invalid)),
        ];
        assert!(run_tree(node, &inputs, &|| false).is_err());
    }
    let malformed = Tree {
        branches: [(vec![], values(&[1.]))].into(),
    };
    assert!(
        run_tree(node, &[malformed, Tree::single(Value::Number(1.))], &|| {
            false
        })
        .is_err()
    );
    let wrong_type = Tree::single(Value::Point([1., 0., 0.]));
    assert!(
        run_tree(
            node,
            &[Tree::single(Value::Number(1.)), wrong_type],
            &|| false
        )
        .is_err()
    );
}

#[test]
fn every_list_result_respects_remaining_count_and_weight() {
    let list = values(&[2., 3.]);
    assert!(
        run_list(
            NodeKind::MassAddition,
            &[&list],
            0,
            MAX_TOTAL_WEIGHT,
            &|| false
        )
        .is_err()
    );
    assert!(run_list(NodeKind::MassAddition, &[&list], MAX_ITEMS, 0, &|| false).is_err());
    let index = values(&[1.]);
    let replacement = values(&[4.]);
    let wrap = values(&[0.]);
    assert!(
        run_list(
            NodeKind::ReplaceItems,
            &[&list, &index, &replacement, &wrap],
            1,
            MAX_TOTAL_WEIGHT,
            &|| false
        )
        .is_err()
    );
    assert!(
        run_list(
            NodeKind::InsertItems,
            &[&list, &index, &replacement],
            MAX_ITEMS,
            2,
            &|| false
        )
        .is_err()
    );
    let frequency = values(&[2.]);
    assert!(
        run_list(
            NodeKind::CullNth,
            &[&list, &frequency],
            0,
            MAX_TOTAL_WEIGHT,
            &|| false
        )
        .is_err()
    );
}

#[test]
fn insertion_preserves_order_at_duplicate_positions_and_empty_input() {
    let list = values(&[10., 20.]);
    let indices = values(&[1., 1., 0., 2.]);
    let inserted = values(&[7., 8.]);
    let got = run_list(
        NodeKind::InsertItems,
        &[&list, &indices, &inserted],
        MAX_ITEMS,
        MAX_TOTAL_WEIGHT,
        &|| false,
    )
    .unwrap();
    assert_eq!(got, values(&[8., 10., 7., 8., 20., 8.]));
    assert_eq!(
        run_list(
            NodeKind::InsertItems,
            &[&[], &values(&[0.]), &values(&[42.])],
            MAX_ITEMS,
            MAX_TOTAL_WEIGHT,
            &|| false
        )
        .unwrap(),
        values(&[42.])
    );
}

#[test]
fn direct_aggregation_reports_overflow_and_cancel() {
    let huge = values(&[f64::MAX, f64::MAX]);
    assert!(
        run_list(
            NodeKind::MassAddition,
            &[&huge],
            MAX_ITEMS,
            MAX_TOTAL_WEIGHT,
            &|| false
        )
        .is_err()
    );
    let list = values(&[1., 2., 3.]);
    assert!(
        run_list(
            NodeKind::MassAddition,
            &[&list],
            MAX_ITEMS,
            MAX_TOTAL_WEIGHT,
            &|| true
        )
        .is_err()
    );
    assert_eq!(
        run_list(
            NodeKind::MassAddition,
            &[&[]],
            MAX_ITEMS,
            MAX_TOTAL_WEIGHT,
            &|| false
        )
        .unwrap(),
        values(&[0.])
    );
    assert_eq!(
        run_list(
            NodeKind::MassMultiplication,
            &[&[]],
            MAX_ITEMS,
            MAX_TOTAL_WEIGHT,
            &|| false
        )
        .unwrap(),
        values(&[1.])
    );
}

#[test]
fn mapper_repeated_variables_and_unmatched_paths_are_lossless() {
    let input = Tree {
        branches: [
            (vec![1, 1], values(&[10.])),
            (vec![1, 2], values(&[20.])),
            (vec![7], vec![]),
        ]
        .into(),
    };
    let got = data_tree::path_mapper(&input, "{A;A}->{A}").unwrap();
    assert_eq!(got.branches[&vec![1]], values(&[10.]));
    assert_eq!(got.branches[&vec![1, 2]], values(&[20.]));
    assert_eq!(got.branches[&vec![7]], vec![]);
    assert_eq!(got.item_count(), input.item_count());
}

#[test]
fn item_matching_rejects_overflow_before_enumeration_and_is_empty_if_any_port_empty() {
    let pair = values(&[1., 2.]);
    let many = vec![pair.as_slice(); usize::BITS as usize];
    assert!(ItemMatches::new(&many, MatchMode::Cross, MAX_ITEMS).is_err());
    let mut empty = many;
    empty[0] = &[];
    assert_eq!(
        ItemMatches::new(&empty, MatchMode::Cross, MAX_ITEMS)
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn member_search_budgets_geometry_comparison_work() {
    use nodes::model::Curve;
    use std::sync::Arc;
    let shape = Value::Curve(Arc::new(Curve {
        points: vec![[1., 2., 3.]; 200],
        ..Curve::default()
    }));
    let list = vec![shape.clone(); 100];
    let members = vec![shape; 100];
    // Only 10,000 pairs, but up to 2,000,000 point comparisons.
    let error = run_list(
        NodeKind::MemberIndex,
        &[&list, &members],
        MAX_ITEMS,
        MAX_TOTAL_WEIGHT,
        &|| false,
    )
    .unwrap_err();
    assert!(error.contains("計算量"));
    let list = values(&[7., 8., 7.]);
    assert_eq!(
        run_list(
            NodeKind::MemberIndex,
            &[&list, &values(&[7.])],
            MAX_ITEMS,
            MAX_TOTAL_WEIGHT,
            &|| false
        )
        .unwrap(),
        values(&[0., 2.])
    );
}

#[test]
fn singleton_simplification_follows_documented_nodes_api_policy() {
    let input = Tree {
        branches: [(vec![4, 2, 9], values(&[1., 2.]))].into(),
    };
    assert_eq!(
        data_tree::simplify(&input).unwrap().branches,
        [(vec![9], values(&[1., 2.]))].into()
    );
}

#[test]
fn public_tree_combinators_limit_ports_and_logical_payload_weight() {
    use nodes::model::Curve;
    use std::sync::Arc;
    let one = values(&[1.]);
    let too_many = vec![one.as_slice(); 65];
    assert!(ItemMatches::new(&too_many, MatchMode::Longest, MAX_ITEMS).is_err());
    let shape = Value::Curve(Arc::new(Curve {
        points: vec![[0.; 3]; 16_000],
        ..Curve::default()
    }));
    assert!(data_tree::dispatch(&vec![shape; 100], &[true, false]).is_err());
    assert_eq!(
        data_tree::dispatch(&values(&[1., 2., 3., 4., 5.]), &[true, false]).unwrap(),
        (values(&[1., 3., 5.]), values(&[2., 4.]))
    );
}

#[test]
fn matrix_flip_preserves_parent_and_reindexes_sparse_siblings() {
    let input = Tree {
        branches: [
            (vec![3, 2], values(&[1., 2.])),
            (vec![3, 5], values(&[3., 4.])),
        ]
        .into(),
    };
    let flipped = data_tree::flip_matrix(&input).unwrap();
    assert_eq!(
        flipped.branches,
        [
            (vec![3, 0], values(&[1., 3.])),
            (vec![3, 1], values(&[2., 4.])),
        ]
        .into()
    );
    let twice = data_tree::flip_matrix(&flipped).unwrap();
    assert_eq!(
        twice.branches,
        [
            (vec![3, 0], values(&[1., 2.])),
            (vec![3, 1], values(&[3., 4.])),
        ]
        .into()
    );
}

// Independent explicit path and item expectations, not GH runtime fixtures.
#[test]
fn signed_shift_paths_preserves_items_empty_branches_and_collision_order() {
    let input = Tree {
        branches: [
            (vec![2, 7, 3], values(&[1., 2.])),
            (vec![2, 7, 8], values(&[3.])),
            (vec![5, 7, 3], values(&[4.])),
            (vec![9, 8, 1], vec![]),
        ]
        .into(),
    };
    let leading = Tree {
        branches: [
            (vec![7, 3], values(&[1., 2., 4.])),
            (vec![7, 8], values(&[3.])),
            (vec![8, 1], vec![]),
        ]
        .into(),
    };
    let trailing = Tree {
        branches: [
            (vec![2, 7], values(&[1., 2., 3.])),
            (vec![5, 7], values(&[4.])),
            (vec![9, 8], vec![]),
        ]
        .into(),
    };
    assert_eq!(data_tree::shift_paths(&input, 1).unwrap(), leading);
    assert_eq!(data_tree::shift_paths(&input, -1).unwrap(), trailing);
    assert_eq!(data_tree::shift_paths(&input, 0).unwrap(), input);
    assert_eq!(data_tree::trim(&input, 1).unwrap(), trailing);
    assert!(data_tree::shift_paths(&input, 3).is_err());
    assert!(data_tree::shift_paths(&input, i32::MIN).is_err());
    let mixed = Tree {
        branches: [(vec![0], vec![]), (vec![2, 3], values(&[5.]))].into(),
    };
    assert!(data_tree::shift_paths(&mixed, -1).is_err());
    assert_eq!(
        data_tree::shift_paths(&Tree::default(), 1).unwrap(),
        Tree::default()
    );
}

#[test]
fn matching_reference_preserves_sparse_paths_empty_branches_and_reuses_last_branch() {
    let a = Tree {
        branches: [
            (vec![2, 7], values(&[1., 2.])),
            (vec![9, 1], vec![]),
            (vec![11, 0], values(&[3.])),
        ]
        .into(),
    };
    let b = Tree {
        branches: [
            (vec![4], values(&[10., 20., 30.])),
            (vec![99], values(&[40., 50.])),
        ]
        .into(),
    };
    let inputs = [a, b];
    let expected = [
        (
            MatchMode::Shortest,
            values(&[1., 2.]),
            values(&[10., 20.]),
            values(&[3.]),
            values(&[40.]),
        ),
        (
            MatchMode::Longest,
            values(&[1., 2., 2.]),
            values(&[10., 20., 30.]),
            values(&[3., 3.]),
            values(&[40., 50.]),
        ),
        (
            MatchMode::Cross,
            values(&[1., 1., 1., 2., 2., 2.]),
            values(&[10., 20., 30., 10., 20., 30.]),
            values(&[3., 3.]),
            values(&[40., 50.]),
        ),
    ];
    for (mode, first_a, first_b, last_a, last_b) in expected {
        let want = vec![
            Tree {
                branches: [
                    (vec![2, 7], first_a),
                    (vec![9, 1], vec![]),
                    (vec![11, 0], last_a),
                ]
                .into(),
            },
            Tree {
                branches: [
                    (vec![2, 7], first_b),
                    (vec![9, 1], vec![]),
                    (vec![11, 0], last_b),
                ]
                .into(),
            },
        ];
        let got = data_tree::match_reference(&inputs, mode, &|| false).unwrap();
        assert_eq!(got, want);
        assert_eq!(
            data_tree::match_reference(&inputs, mode, &|| false).unwrap(),
            got
        );
        if mode == MatchMode::Cross {
            assert_eq!(data_tree::cross_reference(&inputs).unwrap(), want);
        }
    }
}

#[test]
fn matching_reference_three_ports_and_empty_tree_contract() {
    let inputs = [
        Tree {
            branches: [(vec![4], values(&[1., 2.]))].into(),
        },
        Tree {
            branches: [(vec![3, 9], values(&[10., 20.]))].into(),
        },
        Tree {
            branches: [(vec![8, 2], values(&[100., 200.]))].into(),
        },
    ];
    let got = data_tree::match_reference(&inputs, MatchMode::Cross, &|| false).unwrap();
    let expected = [
        values(&[1., 1., 1., 1., 2., 2., 2., 2.]),
        values(&[10., 10., 20., 20., 10., 10., 20., 20.]),
        values(&[100., 200., 100., 200., 100., 200., 100., 200.]),
    ];
    for (tree, items) in got.into_iter().zip(expected) {
        assert_eq!(tree.branches, [(vec![3, 9], items)].into());
    }
    let absent = [Tree::default(), inputs[0].clone()];
    for mode in [MatchMode::Shortest, MatchMode::Longest, MatchMode::Cross] {
        let empty = Tree {
            branches: [(vec![4], vec![])].into(),
        };
        assert_eq!(
            data_tree::match_reference(&absent, mode, &|| false).unwrap(),
            vec![empty.clone(), empty]
        );
        assert!(
            data_tree::match_reference(&[], mode, &|| false)
                .unwrap()
                .is_empty()
        );
    }
}

#[test]
fn matching_reference_branch_limit_combination_budget_and_cancellation() {
    use std::cell::Cell;

    let large = Tree {
        branches: (0..MAX_ITEMS)
            .rev()
            .map(|i| (vec![i as u32], vec![Value::Number(i as f64)]))
            .collect(),
    };
    let singleton = Tree {
        branches: [(vec![100_000], values(&[7.]))].into(),
    };
    let got =
        data_tree::match_reference(&[large.clone(), singleton], MatchMode::Longest, &|| false)
            .unwrap();
    assert_eq!(got[0], large);
    assert_eq!(got[1].branches.len(), MAX_ITEMS);
    assert_eq!(got[1].item_count(), MAX_ITEMS);
    assert!(
        got[1]
            .branches
            .values()
            .all(|v| v.as_slice() == [Value::Number(7.)])
    );
    let too_many = Tree {
        branches: (0..=MAX_ITEMS).map(|i| (vec![i as u32], vec![])).collect(),
    };
    assert!(data_tree::match_reference(&[too_many], MatchMode::Longest, &|| false).is_err());

    let a = Tree {
        branches: [
            (vec![0], vec![Value::Number(1.); MAX_ITEMS / 4]),
            (vec![1], vec![Value::Number(2.); MAX_ITEMS / 4 + 1]),
        ]
        .into(),
    };
    let b = Tree::single(Value::Number(3.));
    let b = data_tree::merge(&[b.clone(), b]).unwrap();
    assert!(data_tree::match_reference(&[a, b], MatchMode::Cross, &|| false).is_err());

    let calls = Cell::new(0);
    let inputs = [
        Tree::single(Value::Number(1.)),
        Tree::single(Value::Number(2.)),
    ];
    let cancelled = data_tree::match_reference(&inputs, MatchMode::Longest, &|| {
        calls.set(calls.get() + 1);
        calls.get() == 3
    });
    assert!(cancelled.is_err());
    assert_eq!(calls.get(), 3);
    assert!(data_tree::match_reference(&[], MatchMode::Cross, &|| true).is_err());
}

#[test]
fn matching_reference_preflights_per_stream_and_combined_geometry_weight() {
    use nodes::model::Curve;
    use std::sync::Arc;

    let curve = Value::Curve(Arc::new(Curve {
        points: vec![[0.; 3]; 1_000],
        ..Curve::default()
    }));
    let shape = Tree::single(curve);
    let driver = |count| Tree {
        branches: [(vec![0], vec![Value::Number(1.); count])].into(),
    };
    for mode in [MatchMode::Longest, MatchMode::Cross] {
        let ok =
            data_tree::match_reference(&[shape.clone(), driver(1_499)], mode, &|| false).unwrap();
        assert_eq!(ok[0].item_count(), 1_499);
        assert_eq!(ok[0].weight(), 1_499_002);
        assert!(
            data_tree::match_reference(&[shape.clone(), driver(1_500)], mode, &|| false).is_err()
        );
        assert!(
            data_tree::match_reference(
                &[shape.clone(), shape.clone(), shape.clone(), driver(1_000)],
                mode,
                &|| false,
            )
            .is_err()
        );
    }
    // Shortest must not count geometry outside the selected prefix.
    let many = Tree {
        branches: [(vec![0], vec![Value::Number(2.); MAX_ITEMS])].into(),
    };
    let ok = data_tree::match_reference(&[many, shape], MatchMode::Shortest, &|| false).unwrap();
    assert_eq!(ok[0].item_count(), 1);
    assert_eq!(ok[1].weight(), 1_002);
}

#[test]
fn reversal_at_item_limit_keeps_paths_empty_branches_and_shared_geometry() {
    use nodes::model::Curve;
    use std::sync::Arc;

    let curve = Arc::new(Curve {
        points: vec![[1., 2., 3.]],
        ..Curve::default()
    });
    let numbers: Vec<_> = (0..MAX_ITEMS - 1)
        .map(|i| Value::Number(i as f64))
        .collect();
    let input = Tree {
        branches: [
            (vec![2, 100], numbers),
            (vec![5], vec![]),
            (vec![9, 1, 7], vec![Value::Curve(curve.clone())]),
        ]
        .into(),
    };
    let result = data_tree::apply_transform(&input, data_tree::PortTransform::Reverse).unwrap();
    assert_eq!(result.item_count(), MAX_ITEMS);
    assert_eq!(result.weight(), input.weight());
    assert_eq!(
        result.branches[&vec![2, 100]][0],
        Value::Number((MAX_ITEMS - 2) as f64)
    );
    assert_eq!(
        result.branches[&vec![2, 100]].last(),
        Some(&Value::Number(0.))
    );
    assert!(result.branches[&vec![5]].is_empty());
    assert!(matches!(
        result.branches[&vec![9, 1, 7]].as_slice(),
        [Value::Curve(shared)] if Arc::ptr_eq(shared, &curve)
    ));
    assert_eq!(data_tree::reverse(&result).unwrap(), input);
}

/// Regression tests moved from insert_no_target_tree_graph.rs.
mod insert_no_target_tree_graph {
    use nodes::engine::Evaluator;
    use nodes::model::Value;
    use nodes::persistence;

    #[test]
    fn saved_insert_items_distinguishes_missing_targets_from_empty_lists() {
        let mut project =
            persistence::decode_project(include_bytes!("fixtures/insert-no-target-tree.morph"))
                .unwrap();
        let mut evaluator = Evaluator::default();
        let mut run = |p: &persistence::Project| {
            let reopened = persistence::decode_project(&serde_json::to_vec(p).unwrap()).unwrap();
            evaluator.evaluate(&reopened.graph, &|| false)
        };
        let evaluation = run(&project);
        let input = evaluation.outputs[&1].as_ref().unwrap();
        assert!(input.branches.is_empty());
        assert!(evaluation.outputs[&3].as_ref().unwrap().branches.is_empty());

        let insert = project.graph.node_mut(3).unwrap();
        insert.inputs.insert("list".into(), 0);
        let evaluation = run(&project);
        let input = evaluation.outputs[&0].as_ref().unwrap();
        assert!(input.branches[&vec![0]].is_empty());
        let result = evaluation.outputs[&3].as_ref().unwrap();
        assert_eq!(result.branches.len(), 1);
        assert_eq!(result.branches[&vec![0]], vec![Value::Number(42.)]);

        // Flatten is an explicit conversion to one branch and runs before the
        // target check. Users can deliberately insert into that empty list.
        let insert = project.graph.node_mut(3).unwrap();
        insert.inputs.insert("list".into(), 1);
        insert.params.insert("__tree_port:list".into(), 1.);
        let evaluation = run(&project);
        let result = evaluation.outputs[&3].as_ref().unwrap();
        assert_eq!(result.branches.len(), 1);
        assert_eq!(result.branches[&vec![0]], vec![Value::Number(42.)]);

        project
            .graph
            .node_mut(0)
            .unwrap()
            .params
            .insert("count".into(), 2.);
        let evaluation = run(&project);
        let result = evaluation.outputs[&3].as_ref().unwrap();
        assert_eq!(
            result.branches[&vec![0]],
            [42., 10., 20.].map(Value::Number)
fn nums(items: &[f64]) -> Vec<Value> {
    items.iter().copied().map(Value::Number).collect()
}

fn inputs<'a>(
    kind: NodeKind,
    list: &'a [Value],
    indices: &'a [Value],
    values: &'a [Value],
    wrap: &'a [Value],
) -> Vec<&'a [Value]> {
    let mut ports = vec![list, indices, values];
    if kind == NodeKind::ReplaceItems {
        ports.push(wrap);
    }
    ports
}

#[test]
fn zero_edits_needs_no_payload_and_still_checks_budgets_and_cancel() {
    use std::cell::Cell;

    let list = nums(&[4., -0.]);
    let wrap = nums(&[0.]);
    for kind in [NodeKind::InsertItems, NodeKind::ReplaceItems] {
        let ports = inputs(kind, &list, &[], &[], &wrap);
        let unchanged = run_list(kind, &ports, MAX_ITEMS, MAX_TOTAL_WEIGHT, &|| false).unwrap();
        assert_eq!(unchanged, list);
        assert!(unchanged[1].number().unwrap().is_sign_negative());

        let items = run_list(kind, &ports, 1, MAX_TOTAL_WEIGHT, &|| false).unwrap_err();
        assert!(items.contains("件数が上限"), "{items}");
        let weight = run_list(kind, &ports, MAX_ITEMS, 1, &|| false).unwrap_err();
        assert!(weight.contains("容量が上限"), "{weight}");

        let checks = Cell::new(0);
        let cancellation = run_list(kind, &ports, MAX_ITEMS, MAX_TOTAL_WEIGHT, &|| {
            checks.set(checks.get() + 1);
            checks.get() == 2
        })
        .unwrap_err();
        assert_eq!(cancellation, "計算を停止しました。");
    }
}

#[test]
fn nonempty_edits_still_require_their_payload() {
    let list = nums(&[4.]);
    let index = nums(&[0.]);
    let wrap = nums(&[0.]);
    for (kind, expected) in [
        (NodeKind::InsertItems, "挿入データがありません。"),
        (NodeKind::ReplaceItems, "置換データがありません。"),
    ] {
        let ports = inputs(kind, &list, &index, &[], &wrap);
        assert_eq!(
            run_list(kind, &ports, MAX_ITEMS, MAX_TOTAL_WEIGHT, &|| false).unwrap_err(),
            expected
        );
    }
}

#[test]
fn empty_edit_branches_survive_project_roundtrip_without_poisoning_a_valid_edit() {
    let mut graph = Graph::default();
    let branches = |a: &[f64], b: &[f64]| Tree {
        branches: [(vec![2, 4], nums(a)), (vec![9], nums(b))].into(),
    };
    let mut make = |tree| {
        let id = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        graph.bake_node(id, &tree).unwrap();
        id
    };
    let base = make(branches(&[4., -0.], &[15.]));
    let index = make(branches(&[], &[0.]));
    let value = make(branches(&[], &[42.]));
    let mut nodes = Vec::new();
    for kind in [NodeKind::InsertItems, NodeKind::ReplaceItems] {
        let node = graph.add(kind, [0.; 2]).unwrap();
        for (source, key) in [(base, "list"), (index, "index"), (value, "value")] {
            graph.connect(source, node, key).unwrap();
        }
        nodes.push(node);
    }
    let persisted = serde_json::to_vec(&Project::new("sparse tree edits", graph)).unwrap();
    let graph = decode_project(&persisted).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    for (node, second_branch) in [(nodes[0], &[42., 15.][..]), (nodes[1], &[42.][..])] {
        let actual = result.outputs[&node].as_ref().unwrap();
        assert_eq!(*actual, branches(&[4., -0.], second_branch));
        assert!(
            actual.branches[&vec![2, 4]][1]
                .number()
                .unwrap()
                .is_sign_negative()
        );
    }
}

#[test]
fn simplify_mixed_depth_removes_shared_nonleading_columns() {
    let input = Tree {
        branches: [
            (vec![6, 7, 3, 0], values(&[20.])),
            (vec![4, 7, 8, 12], vec![]),
            (vec![4, 7, 3], values(&[10., 11.])),
            (vec![6, 7, 9, 2], values(&[30.])),
        ]
        .into(),
    };
    let expected = Tree {
        branches: [
            (vec![4, 3], values(&[10., 11.])),
            (vec![4, 8, 12], vec![]),
            (vec![6, 3, 0], values(&[20.])),
            (vec![6, 9, 2], values(&[30.])),
        ]
        .into(),
    };
    assert_eq!(data_tree::simplify(&input).unwrap(), expected);
    assert_eq!(data_tree::simplify(&expected).unwrap(), expected);
    assert_eq!(
        data_tree::apply_transform(&input, data_tree::PortTransform::Simplify).unwrap(),
        expected
    );
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::SimplifyTree, [0., 0.]).unwrap();
    assert_eq!(
        run_tree(graph.node(id).unwrap(), &[input], &|| false).unwrap(),
        expected
    );
}

#[test]
fn simplify_mixed_depth_never_erases_a_shortest_path_or_its_empty_branch() {
    let input = Tree {
        branches: [
            (vec![5, 7], vec![]),
            (vec![5, 7, 9], values(&[1.])),
            (vec![5, 7, 10], values(&[2.])),
        ]
        .into(),
    };
    let expected = Tree {
        branches: [
            (vec![7], vec![]),
            (vec![7, 9], values(&[1.])),
            (vec![7, 10], values(&[2.])),
        ]
        .into(),
    };
    assert_eq!(data_tree::simplify(&input).unwrap(), expected);
    assert_eq!(data_tree::simplify(&expected).unwrap(), expected);
    assert_eq!(
        data_tree::simplify(&Tree::default()).unwrap(),
        Tree::default()
    );
}

#[test]
fn path_and_branch_distinguish_sparse_empty_and_missing_paths() {
    let max = i32::MAX as u32;
    let input = Tree {
        branches: [
            (vec![10, max], values(&[90.])),
            (vec![2], vec![]),
            (vec![2, 9], values(&[1., 2.])),
        ]
        .into(),
    };
    assert!(data_tree::validate_path(&[max; 32]).is_ok());
    assert!(data_tree::validate_path(&[]).is_err());
    assert!(data_tree::validate_path(&[0; 33]).is_err());
    assert!(data_tree::validate_path(&[max + 1]).is_err());
    assert_eq!(data_tree::path_text(&[2, 9]), "{2;9}");
    assert_eq!(data_tree::branch(&input, &[2]), Some(&[][..]));
    assert_eq!(data_tree::branch(&input, &[2, 8]), None);
    assert_eq!(
        data_tree::branch(&input, &[2, 9]),
        Some(values(&[1., 2.]).as_slice())
    );
    assert_eq!(
        data_tree::statistics(&input),
        vec![(vec![2], 0), (vec![2, 9], 2), (vec![10, max], 1)]
    );
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::TreeBranch, [0., 0.]).unwrap();
    let node = graph.node(id).unwrap();
    let selected = run_tree(
        node,
        &[input.clone(), Tree::single(Value::Number(2.))],
        &|| false,
    )
    .unwrap();
    assert_eq!(
        selected,
        Tree {
            branches: [(vec![2], vec![])].into()
        }
    );
    assert!(run_tree(node, &[input, Tree::single(Value::Number(3.))], &|| false).is_err());
}

#[test]
fn flatten_and_graft_have_explicit_sparse_mixed_depth_expectations() {
    let input = Tree {
        branches: [
            (vec![10], values(&[8.])),
            (vec![2, 9], values(&[5., 6.])),
            (vec![2], values(&[1., 2.])),
            (vec![7], vec![]),
        ]
        .into(),
    };
    assert_eq!(
        data_tree::flatten(&input).unwrap(),
        Tree {
            branches: [(vec![0], values(&[1., 2., 5., 6., 8.]))].into()
        }
    );
    assert_eq!(
        data_tree::graft(&input).unwrap(),
        Tree {
            branches: [
                (vec![2, 0], values(&[1.])),
                (vec![2, 1], values(&[2.])),
                (vec![2, 9, 0], values(&[5.])),
                (vec![2, 9, 1], values(&[6.])),
                (vec![7], vec![]),
                (vec![10, 0], values(&[8.])),
            ]
            .into()
        }
    );
    assert_eq!(
        data_tree::flatten(&Tree::default()).unwrap(),
        Tree {
            branches: [(vec![0], vec![])].into()
        }
    );
}

#[test]
fn mapper_collisions_follow_numeric_source_path_order() {
    let input = Tree {
        branches: [
            (vec![10, 4], values(&[30.])),
            (vec![2, 4], values(&[10., 11.])),
            (vec![2, 8], vec![]),
            (vec![4], values(&[20.])),
            (vec![90], vec![]),
        ]
        .into(),
    };
    assert_eq!(
        data_tree::path_mapper(&input, "{A;B}->{B}").unwrap(),
        Tree {
            branches: [
                (vec![4], values(&[10., 11., 20., 30.])),
                (vec![8], vec![]),
                (vec![90], vec![]),
            ]
            .into()
        }
    );
}

#[test]
fn flip_matrix_rejects_mixed_depth_and_keeps_explicit_empty_rows() {
    let empty = Tree {
        branches: [(vec![3, 2], vec![]), (vec![3, 9], vec![])].into(),
    };
    assert_eq!(data_tree::flip_matrix(&empty).unwrap(), empty);
    let mixed = Tree {
        branches: [
            (vec![3], values(&[1., 2.])),
            (vec![3, 2], values(&[3., 4.])),
        ]
        .into(),
    };
    assert!(data_tree::flip_matrix(&mixed).is_err());
    let ragged = Tree {
        branches: [(vec![3, 2], values(&[1.])), (vec![3, 9], vec![])].into(),
    };
    assert!(data_tree::flip_matrix(&ragged).is_err());
}
