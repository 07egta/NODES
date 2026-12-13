//! Public evaluator regressions for bounded temporary storage.
use nodes::data_tree::MATCH_PARAM;
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{Project, decode_project};
use std::sync::atomic::{AtomicUsize, Ordering};

fn tree(entries: &[(&[u32], &[f64])]) -> Tree {
    Tree {
        branches: entries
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

fn bake(graph: &mut Graph, input: &Tree) -> NodeId {
    let id = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph.bake_node(id, input).unwrap();
    id
}

fn unary(graph: &mut Graph, source: NodeId, kind: NodeKind) -> NodeId {
    let id = graph.add(kind, [0., 0.]).unwrap();
    graph.connect(source, id, "tree").unwrap();
    id
}

fn bits(tree: &Tree) -> Vec<(Vec<u32>, Vec<u64>)> {
    tree.branches
        .iter()
        .map(|(path, values)| {
            (
                path.clone(),
                values
                    .iter()
                    .map(|v| v.number().unwrap().to_bits())
                    .collect(),
            )
        })
        .collect()
}

#[test]
fn borrowed_tree_graph_preserves_paths_values_empty_branches_and_old_codec() {
    let mut graph = Graph::default();
    let input = tree(&[(&[7, 0], &[-0., 1.]), (&[7, 2], &[]), (&[7, 8], &[3.])]);
    let source = bake(&mut graph, &input);
    let simplified = unary(&mut graph, source, NodeKind::SimplifyTree);
    let stats = unary(&mut graph, source, NodeKind::TreeStatistics);
    let merged = graph.add(NodeKind::MergeTree, [0., 0.]).unwrap();
    let entwined = graph.add(NodeKind::EntwineTree, [0., 0.]).unwrap();
    let guide = bake(
        &mut graph,
        &tree(&[(&[9], &[0.]), (&[10], &[]), (&[11], &[0., 0.])]),
    );
    let unflattened = graph.add(NodeKind::UnflattenTree, [0., 0.]).unwrap();
    for node in [merged, entwined] {
        graph.connect(source, node, "a").unwrap();
        graph.connect(source, node, "b").unwrap();
    }
    graph.connect(source, unflattened, "a").unwrap();
    graph.connect(guide, unflattened, "guide").unwrap();
    let serialized = serde_json::to_vec(&Project::new("memory contract", graph)).unwrap();
    let reopened = decode_project(&serialized).unwrap();
    let evaluation = Evaluator::default().evaluate(&reopened.graph, &|| false);
    let expected = [
        (source, input.clone()),
        (
            simplified,
            tree(&[(&[0], &[-0., 1.]), (&[2], &[]), (&[8], &[3.])]),
        ),
        (
            stats,
            tree(&[(&[7, 0], &[2.]), (&[7, 2], &[0.]), (&[7, 8], &[1.])]),
        ),
        (
            merged,
            tree(&[
                (&[7, 0], &[-0., 1., -0., 1.]),
                (&[7, 2], &[]),
                (&[7, 8], &[3., 3.]),
            ]),
        ),
        (
            entwined,
            tree(&[
                (&[0, 7, 0], &[-0., 1.]),
                (&[0, 7, 2], &[]),
                (&[0, 7, 8], &[3.]),
                (&[1, 7, 0], &[-0., 1.]),
                (&[1, 7, 2], &[]),
                (&[1, 7, 8], &[3.]),
            ]),
        ),
        (
            unflattened,
            tree(&[(&[9], &[-0.]), (&[10], &[]), (&[11], &[1., 3.])]),
        ),
    ];
    for (id, expected) in expected {
        assert_eq!(
            bits(evaluation.outputs[&id].as_ref().unwrap()),
            bits(&expected)
        );
    }
}

#[test]
fn sparse_repeated_edit_and_cancel_recovery_match_literal_paths() {
    let mut graph = Graph::default();
    let input = Tree {
        branches: (0..4096)
            .map(|i| {
                let values = if i % 7 == 0 {
                    Vec::new()
                } else {
                    vec![Value::Number(f64::from(i))]
                };
                (vec![7, i], values)
            })
            .collect(),
    };
    let source = bake(&mut graph, &input);
    let legacy = graph.add(NodeKind::Add, [0., 0.]).unwrap();
    let ordinal = graph.add(NodeKind::Add, [0., 0.]).unwrap();
    for node in [legacy, ordinal] {
        graph.connect(source, node, "a").unwrap();
    }
    graph
        .node_mut(ordinal)
        .unwrap()
        .params
        .insert(MATCH_PARAM.into(), 0.);
    let mut evaluator = Evaluator::default();
    evaluator.set_max_threads(1);
    for offset in [1., 2., 1.] {
        for node in [legacy, ordinal] {
            graph
                .node_mut(node)
                .unwrap()
                .params
                .insert("b".into(), offset);
        }
        let result = evaluator.evaluate(&graph, &|| false);
        for id in [legacy, ordinal] {
            let got = result.outputs[&id].as_ref().unwrap();
            assert_eq!(got.branches.len(), 4096);
            for (path, items) in &got.branches {
                assert_eq!(path[0], 7);
                let i = path[1];
                if i % 7 == 0 {
                    assert!(items.is_empty());
                } else {
                    assert_eq!(items, &[Value::Number(f64::from(i) + offset)]);
                }
            }
        }
    }
    graph
        .node_mut(legacy)
        .unwrap()
        .params
        .insert("b".into(), 3.);
    let polls = AtomicUsize::new(0);
    let cancelled = evaluator.evaluate(&graph, &|| polls.fetch_add(1, Ordering::Relaxed) >= 256);
    assert!(cancelled.cancelled);
    let recovered = evaluator.evaluate(&graph, &|| false);
    assert_eq!(
        recovered.outputs,
        Evaluator::default().evaluate(&graph, &|| false).outputs
    );
    assert!(!recovered.cancelled);
    assert_eq!(
        recovered.outputs[&legacy].as_ref().unwrap().branches[&vec![7, 1]],
        [Value::Number(4.)]
    );
}
