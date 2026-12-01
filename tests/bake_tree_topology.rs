use nodes::data_tree::MAX_DEPTH;
use nodes::engine::Evaluator;
use nodes::model::{Graph, MAX_ITEMS, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{Project, decode_project};

fn live_graph() -> (Graph, NodeId, NodeId, NodeId) {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    graph
        .node_mut(source)
        .unwrap()
        .params
        .insert("value".into(), 5.);
    let target = graph.add(NodeKind::Add, [0.; 2]).unwrap();
    let flatten = graph.add(NodeKind::Flatten, [0.; 2]).unwrap();
    graph.connect(source, target, "a").unwrap();
    graph.connect(target, flatten, "geometry").unwrap();
    (graph, source, target, flatten)
}

#[test]
fn oversized_empty_paths_cannot_cut_the_live_wire_or_poison_the_saved_graph() {
    let (mut graph, _, target, flatten) = live_graph();
    let before = graph.clone();
    let malformed = Tree {
        branches: (0..=MAX_ITEMS as u32).map(|i| (vec![i], vec![])).collect(),
    };
    let refused = graph.bake_node(target, &malformed);
    let evaluated = Evaluator::default().evaluate(&graph, &|| false);
    let bytes = serde_json::to_vec(&Project::new("branch cap", graph.clone())).unwrap();
    let loaded = decode_project(&bytes);
    assert!(
        refused.is_err(),
        "unexpected bake={refused:?}; graph reload error={:?}; evaluator={:?}",
        loaded.as_ref().err(),
        evaluated.outputs[&target],
    );
    assert_eq!(graph, before);
    assert!(loaded.is_ok());
    assert_eq!(
        evaluated.outputs[&flatten],
        Ok(Tree::single(Value::Number(15.)))
    );
}

#[test]
fn invalid_tree_paths_are_refused_before_any_changes_to_the_native_graph() {
    let (graph, _, target, flatten) = live_graph();
    let paths = [vec![], vec![i32::MAX as u32 + 1], vec![0; MAX_DEPTH + 1]];
    let mut unexpected = Vec::new();
    for path in paths {
        let mut candidate = graph.clone();
        let malformed = Tree {
            branches: [(path.clone(), vec![Value::Number(3.)])].into(),
        };
        if let Err(error) = candidate.bake_node(target, &malformed) {
            assert!(error.contains("パス"), "{error}");
            assert_eq!(candidate, graph);
        } else {
            let evaluated = Evaluator::default().evaluate(&candidate, &|| false);
            unexpected.push((path, evaluated.outputs[&flatten].clone()));
        }
    }
    assert!(
        unexpected.is_empty(),
        "invalid freezes reached graph: {unexpected:?}"
    );
}

#[test]
fn valid_deep_frozen_tree_round_trips_with_empty_branch_and_saved_wires() {
    let (mut graph, source, target, _) = live_graph();
    let path = vec![i32::MAX as u32; MAX_DEPTH];
    let tree = Tree {
        branches: [(vec![2], vec![Value::Number(-0.)]), (path, vec![])].into(),
    };
    graph.bake_node(target, &tree).unwrap();
    let bytes = serde_json::to_vec(&Project::new("valid deep bake", graph)).unwrap();
    let mut reopened = decode_project(&bytes).unwrap().graph;
    let eval = Evaluator::default().evaluate(&reopened, &|| false);
    assert_eq!(eval.outputs[&target], Ok(tree));
    assert!(
        eval.outputs[&target].as_ref().unwrap().branches[&vec![2]][0]
            .number()
            .unwrap()
            .is_sign_negative()
    );
    reopened.unbake_node(target).unwrap();
    assert_eq!(
        reopened.node(target).unwrap().inputs.get("a"),
        Some(&source)
    );
}
