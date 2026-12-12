//! Independent Tree Branch graph and selector-boundary fixtures on top of #1558.
//! These assert NODES' Maintain Paths policy, not a captured GH runtime oracle.
use nodes::data_tree::MAX_DEPTH;
use nodes::data_tree_nodes::run_tree;
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{Project, decode_project};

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

fn baked(graph: &mut Graph, tree: &Tree) -> NodeId {
    let id = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph.bake_node(id, tree).unwrap();
    id
}

#[test]
fn saved_graph_selects_exact_mixed_depth_paths_and_preserves_topology() {
    let source_tree = numbers(&[
        (&[2], &[10., 10., -0.]),
        (&[2, 7], &[]),
        (&[19, 0, 4], &[40., 41.]),
        (&[30], &[90.]),
    ]);
    let selectors = numbers(&[
        (&[4, 1], &[19., 0., 4.]),
        (&[9], &[2.]),
        (&[11, 8], &[2., 7.]),
    ]);
    let expected = numbers(&[
        (&[2], &[10., 10., -0.]),
        (&[2, 7], &[]),
        (&[19, 0, 4], &[40., 41.]),
    ]);
    let mut graph = Graph::default();
    let source = baked(&mut graph, &source_tree);
    let path = baked(&mut graph, &selectors);
    let branch = graph.add(NodeKind::TreeBranch, [0., 0.]).unwrap();
    let downstream = graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    graph.connect(source, branch, "tree").unwrap();
    graph.connect(path, branch, "path").unwrap();
    graph.connect(branch, downstream, "value").unwrap();

    let bytes = serde_json::to_vec(&Project::new("Tree Branch paths", graph)).unwrap();
    let reopened = decode_project(&bytes).unwrap();
    let result = Evaluator::default().evaluate(&reopened.graph, &|| false);
    assert_eq!(result.outputs[&source], Ok(source_tree));
    for id in [branch, downstream] {
        let output = result.outputs[&id].as_ref().unwrap();
        assert_eq!(output, &expected);
        assert_eq!(output.item_count(), 5);
        assert!(output.branches[&vec![2, 7]].is_empty());
        assert!(
            output.branches[&vec![2]][2]
                .number()
                .unwrap()
                .is_sign_negative()
        );
    }
}

#[test]
fn missing_later_path_is_atomic_and_valid_reconnection_recovers() {
    let mut graph = Graph::default();
    let source_tree = numbers(&[(&[2, 7], &[10., 20.]), (&[4], &[])]);
    let source = baked(&mut graph, &source_tree);
    let valid = baked(&mut graph, &numbers(&[(&[100], &[2., 7.])]));
    let invalid = baked(
        &mut graph,
        &numbers(&[(&[0], &[2., 7.]), (&[8], &[7., 0.])]),
    );
    let empty = baked(&mut graph, &numbers(&[(&[100], &[4.])]));
    let branch = graph.add(NodeKind::TreeBranch, [0., 0.]).unwrap();
    let downstream = graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    graph.connect(source, branch, "tree").unwrap();
    graph.connect(valid, branch, "path").unwrap();
    graph.connect(branch, downstream, "value").unwrap();
    let mut evaluator = Evaluator::default();
    let expected = numbers(&[(&[2, 7], &[10., 20.])]);
    let first = evaluator.evaluate(&graph, &|| false);
    assert_eq!(first.outputs[&branch], Ok(expected.clone()));
    assert_eq!(first.outputs[&downstream], Ok(expected.clone()));

    graph.connect(invalid, branch, "path").unwrap();
    let failed = evaluator.evaluate(&graph, &|| false);
    let message = failed.outputs[&branch].as_ref().unwrap_err();
    assert!(message.contains("{7;0}"), "{message}");
    assert!(failed.outputs[&downstream].is_err());
    assert_eq!(failed.outputs[&source], Ok(source_tree));

    graph.connect(empty, branch, "path").unwrap();
    let recovered = evaluator.evaluate(&graph, &|| false);
    let expected_empty = numbers(&[(&[4], &[])]);
    assert_eq!(recovered.outputs[&branch], Ok(expected_empty.clone()));
    assert_eq!(recovered.outputs[&downstream], Ok(expected_empty));

    graph.connect(valid, branch, "path").unwrap();
    let restored = evaluator.evaluate(&graph, &|| false);
    assert_eq!(restored.outputs[&branch], Ok(expected.clone()));
    assert_eq!(restored.outputs[&downstream], Ok(expected));
}

#[test]
fn numeric_path_bounds_and_branchless_input_remain_distinct() {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::TreeBranch, [0., 0.]).unwrap();
    let node = graph.node(id).unwrap();
    let high = i32::MAX as u32;
    let key = vec![high; MAX_DEPTH];
    let path_values = vec![f64::from(high); MAX_DEPTH];
    let source = numbers(&[(&key, &[8.])]);
    let selector = numbers(&[(&[0], &path_values)]);
    assert_eq!(
        run_tree(node, &[source.clone(), selector], &|| false),
        Ok(source.clone())
    );

    let too_deep = vec![0.; MAX_DEPTH + 1];
    for invalid in [vec![-1.], vec![0.5], vec![f64::from(high) + 1.], too_deep] {
        let selector = numbers(&[(&[0], &invalid)]);
        assert!(run_tree(node, &[source.clone(), selector], &|| false).is_err());
    }
    let no_paths = Tree::default();
    assert!(run_tree(node, &[source, no_paths], &|| false).is_err());

    let missing = numbers(&[(&[0], &[0.])]);
    let error = run_tree(node, &[Tree::default(), missing], &|| false).unwrap_err();
    assert!(error.contains("{0}"), "{error}");
}
