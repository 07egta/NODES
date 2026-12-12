use nodes::data_tree::PORT_PREFIX;
use nodes::engine::{Evaluation, Evaluator};
use nodes::gh_sets::run_tree;
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{Project, decode_project};

fn output(evaluation: &Evaluation, id: NodeId) -> &Tree {
    evaluation.outputs[&id].as_ref().unwrap()
}

#[test]
fn split_tree_graph_updates_mask_side_cache_and_preserves_native_file() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Series, [0., 0.]).unwrap();
    graph.node_mut(source).unwrap().params.extend([
        ("start".into(), 10.),
        ("step".into(), 2.),
        ("count".into(), 3.),
    ]);
    let split = graph.add(NodeKind::SplitTree, [20., 0.]).unwrap();
    graph.connect(source, split, "tree").unwrap();
    let node = graph.node_mut(split).unwrap();
    node.params.insert(format!("{PORT_PREFIX}tree"), 2.);
    node.script = "{0;1}".into();
    let mut evaluator = Evaluator::default();
    let first = evaluator.evaluate(&graph, &|| false);
    assert_eq!(
        output(&first, split).branches,
        [(vec![0, 1], vec![Value::Number(12.)])].into()
    );

    graph
        .node_mut(split)
        .unwrap()
        .params
        .insert("side".into(), 1.);
    let complement = evaluator.evaluate(&graph, &|| false);
    assert_eq!(complement.cached, 1);
    assert_eq!(
        output(&complement, split).branches,
        [
            (vec![0, 0], vec![Value::Number(10.)]),
            (vec![0, 2], vec![Value::Number(14.)]),
        ]
        .into()
    );

    graph.node_mut(split).unwrap().script = "{0;2}".into();
    let edited = evaluator.evaluate(&graph, &|| false);
    assert_eq!(edited.cached, 1);
    assert_eq!(
        output(&edited, split).branches,
        [
            (vec![0, 0], vec![Value::Number(10.)]),
            (vec![0, 1], vec![Value::Number(12.)]),
        ]
        .into()
    );
    let expected = output(&edited, split).clone();
    let bytes = serde_json::to_vec(&Project::new("Split tree", graph)).unwrap();
    let reopened = decode_project(&bytes).unwrap();
    assert_eq!(reopened.graph.node(split).unwrap().script, "{0;2}");
    assert_eq!(
        output(
            &Evaluator::default().evaluate(&reopened.graph, &|| false),
            split
        ),
        &expected
    );

    let mut graph = reopened.graph;
    graph.bake_node(split, &expected).unwrap();
    assert!(!graph.node(split).unwrap().inputs.contains_key("tree"));
    graph
        .node_mut(source)
        .unwrap()
        .params
        .insert("start".into(), 100.);
    let mut evaluator = Evaluator::default();
    assert_eq!(
        output(&evaluator.evaluate(&graph, &|| false), split),
        &expected
    );
    graph.unbake_node(split).unwrap();
    assert_eq!(graph.node(split).unwrap().inputs.get("tree"), Some(&source));
    assert_eq!(
        output(&evaluator.evaluate(&graph, &|| false), split).branches,
        [
            (vec![0, 0], vec![Value::Number(100.)]),
            (vec![0, 1], vec![Value::Number(102.)]),
        ]
        .into()
    );
}

#[test]
fn split_tree_complements_explicit_empty_branches_without_flattening() {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::SplitTree, [0., 0.]).unwrap();
    let node = graph.node_mut(id).unwrap();
    node.script = "{0;*}".into();
    let source = Tree {
        branches: [
            (vec![0, 2], vec![]),
            (vec![0, 4], vec![Value::Number(8.)]),
            (vec![2], vec![]),
        ]
        .into(),
    };
    let side = |n| Tree {
        branches: [(vec![0], vec![Value::Number(n)])].into(),
    };
    let matched = run_tree(node, &[source.clone(), side(0.)], &|| false).unwrap();
    let unmatched = run_tree(node, &[source.clone(), side(1.)], &|| false).unwrap();
    assert_eq!(matched.branches[&vec![0, 2]], vec![]);
    assert_eq!(matched.branches[&vec![0, 4]], vec![Value::Number(8.)]);
    assert_eq!(unmatched.branches[&vec![2]], vec![]);
    assert_eq!(
        matched.branches.len() + unmatched.branches.len(),
        source.branches.len()
    );
}

#[test]
fn split_tree_rejects_impossible_saved_masks_and_recovers_on_both_sides() {
    use nodes::data_tree::MAX_DEPTH;

    let highest = i32::MAX as u32;
    let full_path = vec![highest; MAX_DEPTH];
    let valid = format!("{{+{highest};{}}}", vec!["*"; MAX_DEPTH - 1].join(";"));
    let too_deep = format!("{{{}}}", vec!["*"; MAX_DEPTH + 1].join(";"));
    let too_high = format!("{{{}}}", highest + 1);
    let short = vec![2];
    let value = Tree {
        branches: [
            (full_path.clone(), vec![]),
            (short.clone(), vec![Value::Number(8.)]),
        ]
        .into(),
    };
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    graph.bake_node(source, &value).unwrap();
    let split = graph.add(NodeKind::SplitTree, [20., 0.]).unwrap();
    graph.connect(source, split, "tree").unwrap();
    graph.node_mut(split).unwrap().script = too_high.clone();
    let bytes = serde_json::to_vec(&Project::new("Split mask bounds", graph)).unwrap();
    let mut graph = decode_project(&bytes).unwrap().graph;
    assert_eq!(graph.node(split).unwrap().script, too_high);

    let mut evaluator = Evaluator::default();
    let mut unexpected = Vec::new();
    for (mask, expected_error) in [(&too_high, "番号"), (&too_deep, "段数")] {
        for side in [0., 1.] {
            let node = graph.node_mut(split).unwrap();
            node.script.clone_from(mask);
            node.params.insert("side".into(), side);
            let result = evaluator.evaluate(&graph, &|| false);
            match &result.outputs[&split] {
                Err(error) if error.contains("マスク") && error.contains(expected_error) => (),
                found => unexpected.push(format!("{mask}, {side}: {found:?}")),
            }
        }
    }
    for (side, expected) in [
        (0., [(full_path, vec![])].into()),
        (1., [(short, vec![Value::Number(8.)])].into()),
    ] {
        let node = graph.node_mut(split).unwrap();
        node.script.clone_from(&valid);
        node.params.insert("side".into(), side);
        let fixed = evaluator.evaluate(&graph, &|| false);
        assert!(fixed.node_timings[&source].cached);
        assert_eq!(output(&fixed, split).branches, expected);
    }
    assert!(
        unexpected.is_empty(),
        "impossible saved masks: {unexpected:#?}"
    );
}
