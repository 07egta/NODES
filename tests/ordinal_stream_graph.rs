use nodes::data_tree::MATCH_PARAM;
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{Project, decode_project};

fn numbers(positions: &[(&[u32], &[f64])]) -> Tree {
    Tree {
        branches: positions
            .iter()
            .map(|(path, items)| {
                (
                    path.to_vec(),
                    items.iter().copied().map(Value::Number).collect(),
                )
            })
            .collect(),
    }
}

fn baked_number(graph: &mut Graph, tree: &Tree) -> NodeId {
    let id = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph.bake_node(id, tree).unwrap();
    id
}

fn wire_add(graph: &mut Graph, a: NodeId, b: NodeId, mode: Option<f64>) -> NodeId {
    let id = graph.add(NodeKind::Add, [0., 0.]).unwrap();
    for (key, source) in [("a", a), ("b", b)] {
        graph.connect(source, id, key).unwrap();
    }
    if let Some(mode) = mode {
        graph
            .node_mut(id)
            .unwrap()
            .params
            .insert(MATCH_PARAM.into(), mode);
    }
    id
}

#[test]
fn ordinal_and_legacy_keep_distinct_branch_contracts_after_reload() {
    let mut graph = Graph::default();
    let a = baked_number(
        &mut graph,
        &numbers(&[(&[2], &[1., 2.]), (&[3, 4], &[]), (&[8, 0], &[3.])]),
    );
    let b = baked_number(&mut graph, &numbers(&[(&[0], &[10.]), (&[9], &[20., 30.])]));
    let legacy = wire_add(&mut graph, a, b, None);
    let ordinal = wire_add(&mut graph, a, b, Some(0.));
    let cross = wire_add(&mut graph, a, b, Some(2.));

    let bytes = serde_json::to_vec(&Project::new("ordinal path semantics", graph)).unwrap();
    let loaded = decode_project(&bytes).unwrap();
    assert!(
        !loaded
            .graph
            .node(legacy)
            .unwrap()
            .params
            .contains_key(MATCH_PARAM)
    );
    let result = Evaluator::default().evaluate(&loaded.graph, &|| false);

    assert_eq!(
        result.outputs[&legacy],
        Ok(numbers(&[
            (&[0], &[]),
            (&[2], &[]),
            (&[3, 4], &[]),
            (&[8, 0], &[]),
            (&[9], &[])
        ])),
    );
    for id in [ordinal, cross] {
        assert_eq!(
            result.outputs[&id],
            Ok(numbers(&[
                (&[2], &[11., 12.]),
                (&[3, 4], &[]),
                (&[8, 0], &[23., 33.])
            ])),
        );
    }
}

#[test]
fn ordinal_cross_budget_error_does_not_return_partial_tree() {
    let mut graph = Graph::default();
    let vals = vec![1.; 129]; // 129² > MAX_ITEMS; neither input individually exceeds it.
    let tree = numbers(&[(&[2], &[1.]), (&[3], &vals)]);
    let a = baked_number(&mut graph, &tree);
    let b = baked_number(&mut graph, &tree);
    let cross = wire_add(&mut graph, a, b, Some(2.));
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert!(!result.cancelled);
    assert_eq!(
        result.outputs[&cross].as_ref().unwrap_err(),
        "枝 {3}: データ照合の件数が上限を超えました。"
    );
}

#[test]
fn cancellation_discards_ordinal_output_and_can_resume_with_the_same_evaluator() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let mut graph = Graph::default();
    let input = vec![1.; 64];
    let tree = numbers(&[(&[2], &[1.]), (&[3], &input)]);
    let a = baked_number(&mut graph, &tree);
    let b = baked_number(&mut graph, &tree);
    let cross = wire_add(&mut graph, a, b, Some(2.));
    let checks = AtomicUsize::new(0);
    let mut evaluator = Evaluator::default();
    let cancelled = evaluator.evaluate(&graph, &|| checks.fetch_add(1, Ordering::Relaxed) >= 800);
    assert!(cancelled.cancelled);
    assert!(!cancelled.outputs.contains_key(&cross));
    assert!(cancelled.outputs[&a].is_ok() && cancelled.outputs[&b].is_ok());

    let resumed = evaluator.evaluate(&graph, &|| false);
    assert!(!resumed.cancelled);
    let output = resumed.outputs[&cross].as_ref().unwrap();
    assert_eq!(output.branches[&vec![2]], vec![Value::Number(2.)]);
    assert_eq!(output.branches[&vec![3]], vec![Value::Number(2.); 64 * 64]);
}
