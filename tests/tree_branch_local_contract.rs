use nodes::data_tree_nodes::run_tree;
use nodes::engine::Evaluator;
use nodes::model::{Graph, MAX_ITEMS, NodeId, NodeKind, Tree, Value};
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

fn extract(source: Tree, selector: Tree) -> Result<Tree, String> {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::TreeBranch, [0.; 2]).unwrap();
    run_tree(graph.node(id).unwrap(), &[source, selector], &|| false)
}

fn bake(graph: &mut Graph, tree: &Tree) -> NodeId {
    let id = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    graph.bake_node(id, tree).unwrap();
    id
}

#[test]
fn saved_graph_maintains_source_paths_with_mixed_depth_and_empty_neighbors() {
    let source = numbers(&[
        (&[2], &[11., 13.]),
        (&[2, 1], &[]),
        (&[2, 1, 0], &[99.]),
        (&[9, 4, 2], &[17.]),
    ]);
    let selector = numbers(&[
        (&[0], &[9., 4., 2.]),
        (&[3], &[]),
        (&[4, 8], &[2.]),
        (&[9], &[2., 1.]),
        (&[10], &[2.]),
    ]);
    let expected = numbers(&[
        (&[2], &[11., 13., 11., 13.]),
        (&[2, 1], &[]),
        (&[9, 4, 2], &[17.]),
    ]);

    let mut graph = Graph::default();
    let tree = bake(&mut graph, &source);
    let paths = bake(&mut graph, &selector);
    let branch = graph.add(NodeKind::TreeBranch, [0.; 2]).unwrap();
    graph.connect(tree, branch, "tree").unwrap();
    graph.connect(paths, branch, "path").unwrap();

    let bytes = serde_json::to_vec(&Project::new("tree branch maintain", graph)).unwrap();
    let graph = decode_project(&bytes).unwrap().graph;
    let mut evaluator = Evaluator::default();
    for _ in 0..2 {
        let result = evaluator.evaluate(&graph, &|| false);
        assert_eq!(result.outputs[&branch], Ok(expected.clone()));
        assert_eq!(result.outputs[&tree], Ok(source.clone()));
    }
}

#[test]
fn missing_exact_path_is_atomic_and_identified_after_a_valid_selection() {
    let source = numbers(&[(&[2, 7], &[3.]), (&[2, 7, 1], &[4.])]);
    let selector = numbers(&[(&[1], &[2., 7.]), (&[8], &[2., 7., 0.])]);
    let error = extract(source, selector).unwrap_err();
    assert!(error.contains("枝"), "{error}");
    assert!(error.contains("{2;7;0}"), "{error}");
}

#[test]
fn empty_source_branch_is_not_a_missing_path_or_an_empty_selector() {
    let source = numbers(&[(&[5, 6], &[])]);
    let selector = numbers(&[(&[7], &[5., 6.])]);
    let actual = extract(source.clone(), selector.clone());
    assert_eq!(actual, Ok(source.clone()));
    assert!(extract(Tree::default(), selector).is_err());
    assert!(extract(source.clone(), Tree::default()).is_err());
    assert!(extract(source, numbers(&[(&[0], &[]), (&[8], &[])])).is_err());
}

#[test]
fn numeric_selector_respects_path_limits_without_truncating_components() {
    let path = vec![i32::MAX as u32; 32];
    let source = numbers(&[(&path, &[42.])]);
    let valid = vec![i32::MAX as f64; 32];
    let actual = extract(source.clone(), numbers(&[(&[0], &valid)]));
    assert_eq!(actual, Ok(source.clone()));
    for invalid in [
        vec![-1.],
        vec![0.5],
        vec![f64::NAN],
        vec![f64::INFINITY],
        vec![i32::MAX as f64 + 1.],
        vec![0.; 33],
    ] {
        assert!(extract(source.clone(), numbers(&[(&[0], &invalid)])).is_err());
    }
}

#[test]
fn repeated_selection_cannot_exceed_the_output_item_budget() {
    let values = vec![3.; MAX_ITEMS / 2 + 1];
    let source = numbers(&[(&[4], &values)]);
    let selector = numbers(&[(&[0], &[4.]), (&[1], &[4.])]);
    let error = extract(source, selector).unwrap_err();
    assert!(error.contains("上限"), "{error}");
}
