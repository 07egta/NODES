use nodes::data_tree_nodes::run_tree;
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};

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

fn run(kind: NodeKind, inputs: &[Tree]) -> Result<Tree, String> {
    let mut graph = Graph::default();
    let id = graph.add(kind, [0., 0.]).unwrap();
    run_tree(graph.node(id).unwrap(), inputs, &|| false)
}

fn baked_number(graph: &mut Graph, tree: &Tree) -> NodeId {
    let id = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph.bake_node(id, tree).unwrap();
    id
}

#[test]
fn tree_branch_extracts_sparse_paths_and_keeps_empty_branches() {
    let tree = numbers(&[(&[2, 7], &[10., 20.]), (&[9, 1], &[]), (&[12, 4], &[30.])]);
    let paths = numbers(&[(&[0], &[2., 7.]), (&[8], &[9., 1.])]);

    assert_eq!(
        run(NodeKind::TreeBranch, &[tree, paths]),
        Ok(numbers(&[(&[2, 7], &[10., 20.]), (&[9, 1], &[])]))
    );
}

#[test]
fn tree_branch_reports_missing_paths_and_repeats_duplicate_requests() {
    let tree = numbers(&[(&[2, 7], &[10., 20.])]);
    let missing = numbers(&[(&[0], &[2., 8.])]);
    assert!(
        run(NodeKind::TreeBranch, &[tree.clone(), missing])
            .unwrap_err()
            .contains("枝")
    );

    let duplicate = numbers(&[(&[0], &[2., 7.]), (&[5], &[2., 7.])]);
    assert_eq!(
        run(NodeKind::TreeBranch, &[tree, duplicate]),
        Ok(numbers(&[(&[2, 7], &[10., 20., 10., 20.])]))
    );
}

#[test]
fn tree_branch_rejects_an_empty_path_selector() {
    let tree = numbers(&[(&[2, 7], &[10.])]);
    let empty = numbers(&[(&[0], &[])]);
    assert!(run(NodeKind::TreeBranch, &[tree, empty]).is_err());
}

#[test]
fn tree_item_matches_multiple_paths_and_indices_with_longest_repetition() {
    let tree = numbers(&[(&[2, 7], &[10., 20., 30.]), (&[9, 1], &[40., 50., 60.])]);
    let paths = numbers(&[(&[0], &[2., 7.]), (&[8], &[9., 1.])]);
    let indices = numbers(&[(&[0], &[1., 2., 0.])]);
    let wrap = numbers(&[(&[0], &[0.])]);

    assert_eq!(
        run(NodeKind::TreeItem, &[tree, paths, indices, wrap]),
        Ok(numbers(&[(&[2, 7], &[20.]), (&[9, 1], &[60., 40.])]))
    );
}

#[test]
fn tree_item_supports_multiple_indices_for_one_path() {
    let tree = numbers(&[(&[2, 7], &[10., 20., 30.])]);
    let paths = numbers(&[(&[0], &[2., 7.])]);
    let indices = numbers(&[(&[0], &[0., 2.])]);
    let wrap = numbers(&[(&[0], &[0.])]);

    assert_eq!(
        run(NodeKind::TreeItem, &[tree, paths, indices, wrap]),
        Ok(numbers(&[(&[2, 7], &[10., 30.])]))
    );
}

#[test]
fn tree_item_wraps_negative_and_positive_indices_only_when_enabled() {
    let tree = numbers(&[(&[2, 7], &[10., 20., 30.])]);
    let paths = numbers(&[(&[0], &[2., 7.])]);
    let negative = numbers(&[(&[0], &[-1.])]);
    let disabled = numbers(&[(&[0], &[0.])]);
    let enabled = numbers(&[(&[0], &[1.])]);

    assert!(
        run(
            NodeKind::TreeItem,
            &[tree.clone(), paths.clone(), negative.clone(), disabled]
        )
        .is_err()
    );
    assert_eq!(
        run(
            NodeKind::TreeItem,
            &[tree.clone(), paths.clone(), negative, enabled.clone()]
        ),
        Ok(numbers(&[(&[2, 7], &[30.])]))
    );

    let out_of_range = numbers(&[(&[0], &[3.])]);
    assert_eq!(
        run(NodeKind::TreeItem, &[tree, paths, out_of_range, enabled]),
        Ok(numbers(&[(&[2, 7], &[10.])]))
    );
}

#[test]
fn tree_item_distinguishes_missing_empty_and_invalid_selections() {
    let tree = numbers(&[(&[2, 7], &[10.]), (&[9, 1], &[])]);
    let index = numbers(&[(&[0], &[0.])]);
    let wrap = numbers(&[(&[0], &[0.])]);

    let missing = numbers(&[(&[0], &[7., 7.])]);
    assert!(
        run(
            NodeKind::TreeItem,
            &[tree.clone(), missing, index.clone(), wrap.clone()]
        )
        .is_err()
    );

    let empty = numbers(&[(&[0], &[9., 1.])]);
    assert!(
        run(
            NodeKind::TreeItem,
            &[tree.clone(), empty, index.clone(), wrap.clone()]
        )
        .is_err()
    );

    let fractional = numbers(&[(&[0], &[0.5])]);
    assert!(
        run(
            NodeKind::TreeItem,
            &[
                tree.clone(),
                numbers(&[(&[0], &[2., 7.])]),
                fractional,
                wrap.clone()
            ]
        )
        .is_err()
    );

    let empty_indices = Tree::default();
    assert!(
        run(
            NodeKind::TreeItem,
            &[tree, numbers(&[(&[0], &[2., 7.])]), empty_indices, wrap]
        )
        .is_err()
    );
}

#[test]
fn legacy_three_input_adapter_keeps_wrap_disabled() {
    let tree = numbers(&[(&[2, 7], &[10., 20., 30.])]);
    let paths = numbers(&[(&[0], &[2., 7.])]);
    let index = numbers(&[(&[0], &[1.])]);
    assert_eq!(
        run(NodeKind::TreeItem, &[tree, paths, index]),
        Ok(numbers(&[(&[2, 7], &[20.])]))
    );
}

#[test]
fn graph_evaluation_uses_wrap_port_and_preserves_legacy_default() {
    let mut graph = Graph::default();
    let tree = baked_number(&mut graph, &numbers(&[(&[2, 7], &[10., 20., 30.])]));
    let paths = baked_number(&mut graph, &numbers(&[(&[0], &[2., 7.])]));
    let index = baked_number(&mut graph, &numbers(&[(&[0], &[-1.])]));
    let item = graph.add(NodeKind::TreeItem, [0., 0.]).unwrap();
    graph.connect(tree, item, "tree").unwrap();
    graph.connect(paths, item, "path").unwrap();
    graph.connect(index, item, "index").unwrap();

    let without_wrap = Evaluator::default()
        .evaluate(&graph, &|| false)
        .outputs
        .remove(&item)
        .unwrap();
    assert!(without_wrap.is_err());

    let wrap = baked_number(&mut graph, &numbers(&[(&[0], &[1.])]));
    graph.connect(wrap, item, "wrap").unwrap();
    let with_wrap = Evaluator::default()
        .evaluate(&graph, &|| false)
        .outputs
        .remove(&item)
        .unwrap();
    assert_eq!(with_wrap, Ok(numbers(&[(&[2, 7], &[30.])])));
}
