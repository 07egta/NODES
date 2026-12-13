//! Partition List: literal expectations, independent of the production partition helper.
//! Public references: applicraft.com/ghcp_sets/ and McNeel forum topic 175068.
//! Empty-path reservations and ordinal multi-branch matching are NODES policies.
use nodes::data_tree::{self, MAX_DEPTH};
use nodes::data_tree_nodes::run_tree;
use nodes::engine::Evaluator;
use nodes::model::{Graph, MAX_ITEMS, NodeKind, Tree, Value};

fn numbers(branches: &[(&[u32], &[f64])]) -> Tree {
    Tree {
        branches: branches
            .iter()
            .map(|(path, values)| {
                (
                    path.to_vec(),
                    values.iter().copied().map(Value::Number).collect(),
                )
            })
            .collect(),
    }
}

fn partition(data: Tree, sizes: Tree) -> Result<Tree, String> {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::PartitionList, [0.; 2]).unwrap();
    run_tree(graph.node(id).unwrap(), &[data, sizes], &|| false)
}

#[test]
fn fixed_size_keeps_short_tail_and_order() {
    let data = numbers(&[(&[3], &[4., 2., 4., 9., 7.])]);
    assert_eq!(
        partition(data.clone(), numbers(&[(&[0], &[2.])])),
        Ok(numbers(&[
            (&[3, 0], &[4., 2.]),
            (&[3, 1], &[4., 9.]),
            (&[3, 2], &[7.]),
        ]))
    );
    assert_eq!(
        partition(data, numbers(&[(&[0], &[99.])])),
        Ok(numbers(&[(&[3, 0], &[4., 2., 4., 9., 7.])]))
    );
}

#[test]
fn cyclic_sizes_repeat_and_clip_final_chunk_without_extra_empty_branch() {
    let data = numbers(&[(&[0], &[0., 1., 2., 3., 4., 5., 6., 7., 8.])]);
    let sizes = numbers(&[(&[0], &[2., 3.])]);
    assert_eq!(
        partition(data, sizes.clone()),
        Ok(numbers(&[
            (&[0, 0], &[0., 1.]),
            (&[0, 1], &[2., 3., 4.]),
            (&[0, 2], &[5., 6.]),
            (&[0, 3], &[7., 8.]),
        ]))
    );
    assert_eq!(
        partition(numbers(&[(&[0], &[0., 1., 2., 3., 4.])]), sizes),
        Ok(numbers(&[(&[0, 0], &[0., 1.]), (&[0, 1], &[2., 3., 4.])]))
    );
}

#[test]
fn broadcast_restarts_pattern_per_source_branch_and_keeps_empty_paths() {
    let data = numbers(&[
        (&[2], &[1., 2., 3., 4., 5., 6.]),
        (&[2, 0], &[]),
        (&[2, 2], &[]),
        (&[4, 9], &[10., 11., 12.]),
        (&[8], &[]),
    ]);
    assert_eq!(
        partition(data, numbers(&[(&[7, 7, 7], &[2., 3.])])),
        Ok(numbers(&[
            (&[2, 0], &[]),
            (&[2, 1], &[1., 2.]),
            (&[2, 2], &[]),
            (&[2, 3], &[3., 4., 5.]),
            (&[2, 4], &[6.]),
            (&[4, 9, 0], &[10., 11.]),
            (&[4, 9, 1], &[12.]),
            (&[8], &[]),
        ]))
    );
    assert_eq!(
        partition(Tree::default(), numbers(&[(&[0], &[1., 2.])])),
        Ok(Tree::default())
    );
    assert_eq!(
        partition(numbers(&[(&[5], &[])]), numbers(&[(&[0], &[1., 2.])])),
        Ok(numbers(&[(&[5], &[])]))
    );
}

#[test]
fn multiple_size_branches_use_ordinal_matching_and_repeat_last_branch() {
    let data = numbers(&[
        (&[2], &[1., 2., 3., 4.]),
        (&[5], &[5., 6., 7., 8.]),
        (&[9], &[9., 10., 11., 12.]),
    ]);
    let sizes = numbers(&[(&[0], &[1., 2.]), (&[1], &[3., 1.])]);
    assert_eq!(
        partition(data, sizes),
        Ok(numbers(&[
            (&[2, 0], &[1.]),
            (&[2, 1], &[2., 3.]),
            (&[2, 2], &[4.]),
            (&[5, 0], &[5., 6., 7.]),
            (&[5, 1], &[8.]),
            (&[9, 0], &[9., 10., 11.]),
            (&[9, 1], &[12.]),
        ]))
    );
    assert_eq!(
        partition(
            numbers(&[(&[9], &[1., 2., 3.])]),
            numbers(&[(&[2], &[1., 2.]), (&[4], &[2., 1.])]),
        ),
        Ok(numbers(&[
            (&[2, 0], &[1.]),
            (&[2, 1], &[2., 3.]),
            (&[4, 0], &[1., 2.]),
            (&[4, 1], &[3.]),
        ]))
    );
}

#[test]
fn invalid_or_missing_sizes_never_silently_fall_back_to_first_value() {
    let data = numbers(&[(&[0], &[1., 2., 3.])]);
    for bad in [0., -1., 1.5, f64::NAN, f64::INFINITY, MAX_ITEMS as f64 + 1.] {
        assert!(partition(data.clone(), numbers(&[(&[0], &[2., bad])])).is_err());
    }
    for sizes in [
        Tree::default(),
        numbers(&[(&[0], &[])]),
        numbers(&[(&[0], &[2., 3.]), (&[1], &[])]),
        Tree::single(Value::Point([1., 2., 3.])),
    ] {
        assert!(partition(data.clone(), sizes).is_err());
    }
}

#[test]
fn variable_pattern_preserves_generic_payload_and_enforces_output_limits() {
    let data = Tree {
        branches: [(
            vec![1],
            vec![
                Value::Point([1., 2., 3.]),
                Value::Number(7.),
                Value::Point([4., 5., 6.]),
            ],
        )]
        .into(),
    };
    let expected = Tree {
        branches: [
            (vec![1, 0], vec![Value::Point([1., 2., 3.])]),
            (
                vec![1, 1],
                vec![Value::Number(7.), Value::Point([4., 5., 6.])],
            ),
        ]
        .into(),
    };
    let sizes = numbers(&[(&[0], &[1., 2.])]);
    assert_eq!(partition(data, sizes.clone()), Ok(expected));
    let deep = vec![0; MAX_DEPTH];
    let data = numbers(&[(&deep, &[1.])]);
    assert!(partition(data, sizes).is_err());
    let data = numbers(&[(&[0], &vec![1.; MAX_ITEMS / 2 + 1])]);
    let sizes = numbers(&[(&[0], &[2., 3.]), (&[1], &[2., 3.])]);
    assert!(partition(data, sizes).is_err());
}

#[test]
fn graph_connected_size_pattern_and_default_size_have_distinct_results() {
    let mut graph = Graph::default();
    let list = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let sizes = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let node = graph.add(NodeKind::PartitionList, [0.; 2]).unwrap();
    graph
        .bake_node(list, &numbers(&[(&[3], &[1., 2., 3., 4., 5., 6.])]))
        .unwrap();
    graph
        .bake_node(sizes, &numbers(&[(&[0], &[1., 3.])]))
        .unwrap();
    graph.connect(list, node, "tree").unwrap();
    let default_result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        default_result.outputs[&node],
        Ok(numbers(&[
            (&[3, 0], &[1., 2.]),
            (&[3, 1], &[3., 4.]),
            (&[3, 2], &[5., 6.]),
        ]))
    );
    graph.connect(sizes, node, "size").unwrap();
    let connected_result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        connected_result.outputs[&node],
        Ok(numbers(&[
            (&[3, 0], &[1.]),
            (&[3, 1], &[2., 3., 4.]),
            (&[3, 2], &[5.]),
            (&[3, 3], &[6.]),
        ]))
    );
}

#[test]
fn scalar_api_is_unchanged_and_variable_partition_can_cancel() {
    let data = numbers(&[(&[0], &[1., 2., 3., 4., 5., 6., 7., 8.])]);
    let expected = numbers(&[
        (&[0, 0], &[1., 2.]),
        (&[0, 1], &[3., 4.]),
        (&[0, 2], &[5., 6.]),
        (&[0, 3], &[7., 8.]),
    ]);
    assert_eq!(data_tree::partition(&data, 2), Ok(expected));
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::PartitionList, [0.; 2]).unwrap();
    let calls = std::cell::Cell::new(0);
    let cancel = || {
        calls.set(calls.get() + 1);
        calls.get() >= 5
    };
    assert!(
        run_tree(
            graph.node(id).unwrap(),
            &[data, numbers(&[(&[0], &[1., 2.])])],
            &cancel,
        )
        .is_err()
    );
}
