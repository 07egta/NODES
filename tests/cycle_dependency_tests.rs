//! Invalid ordinary dependencies are rejected before execution; local loops are legal.
use nodes::engine::Evaluator;
use nodes::model::{Graph, MAX_NODES, NodeId, NodeKind};

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn assert_rejected_without_evaluation(graph: &Graph, witness: &str) -> String {
    let error = graph.validate().unwrap_err();
    assert!(error.contains(witness), "{error}");
    let mut evaluator = Evaluator::default();
    let result = evaluator.evaluate(graph, &|| false);
    assert!(!result.cancelled);
    assert_eq!((result.computed, result.cached), (0, 0));
    assert!(result.node_timings.is_empty());
    assert_eq!(result.outputs.len(), graph.nodes.len());
    assert!(
        result
            .outputs
            .values()
            .all(|output| output.as_ref().is_err_and(|actual| actual == &error))
    );
    error
}

#[test]
fn direct_self_wire_is_atomic_and_deserialized_self_wire_is_rejected() {
    let mut graph = Graph::default();
    let node = add(&mut graph, NodeKind::Add);
    let before = graph.clone();
    let error = graph.connect(node, node, "a").unwrap_err();
    assert!(error.contains("#0 → #0"), "{error}");
    assert_eq!(graph, before);

    graph
        .node_mut(node)
        .unwrap()
        .inputs
        .insert("a".into(), node);
    let bytes = serde_json::to_vec(&graph).unwrap();
    let loaded: Graph = serde_json::from_slice(&bytes).unwrap();
    assert_rejected_without_evaluation(&loaded, "#0 → #0");
}

#[test]
fn cycle_witness_excludes_downstream_and_unrelated_nodes_and_recovers() {
    let mut graph = Graph::default();
    let downstream = add(&mut graph, NodeKind::Add);
    let number = add(&mut graph, NodeKind::Number);
    let a = add(&mut graph, NodeKind::Add);
    let b = add(&mut graph, NodeKind::Add);
    let c = add(&mut graph, NodeKind::Add);
    graph.connect(number, a, "a").unwrap();
    graph.connect(a, b, "a").unwrap();
    graph.connect(a, b, "b").unwrap();
    graph.connect(b, c, "a").unwrap();
    graph.connect(c, downstream, "a").unwrap();
    let before = graph.clone();
    let expected = "#2 → #3 → #4 → #2";
    assert!(graph.connect(c, a, "a").unwrap_err().contains(expected));
    assert_eq!(graph, before);

    graph.node_mut(a).unwrap().inputs.insert("a".into(), c);
    let error = assert_rejected_without_evaluation(&graph, expected);
    assert!(!error.contains("#0"));
    assert!(!error.contains("#1"));
    graph.nodes.reverse();
    assert_eq!(graph.validate().unwrap_err(), error);

    // A rejected revision must not prevent the same evaluator from recovering.
    let mut evaluator = Evaluator::default();
    let warm = evaluator.evaluate(&before, &|| false);
    assert!(warm.outputs.values().all(Result::is_ok));
    let invalid = evaluator.evaluate(&graph, &|| false);
    assert_eq!((invalid.computed, invalid.cached), (0, 0));
    graph.node_mut(a).unwrap().inputs.insert("a".into(), number);
    let repaired = evaluator.evaluate(&graph, &|| false);
    assert_eq!(repaired.outputs, warm.outputs);
    assert!(!repaired.cancelled);
}

#[test]
fn hidden_wire_has_a_directional_witness_and_channel_change_rolls_back() {
    let mut graph = Graph::default();
    let receiver = add(&mut graph, NodeKind::RemoteReceive);
    let value = add(&mut graph, NodeKind::Add);
    let sender = add(&mut graph, NodeKind::RemoteSend);
    nodes::remote_nodes::set_channel(&mut graph, sender, "a").unwrap();
    nodes::remote_nodes::set_channel(&mut graph, receiver, "b").unwrap();
    graph.connect(receiver, value, "a").unwrap();
    graph.connect(value, sender, "value").unwrap();
    let before = graph.clone();
    let expected = "#0 → #1 →[無線] #0";
    let error = nodes::remote_nodes::set_channel(&mut graph, receiver, "a").unwrap_err();
    assert!(error.contains(expected), "{error}");
    assert_eq!(graph, before);
    graph.node_mut(receiver).unwrap().script = "a".into();
    assert_rejected_without_evaluation(&graph, expected);
}

#[test]
fn maximum_sparse_ring_uses_a_bounded_iterative_diagnostic() {
    let mut graph = Graph::default();
    let seed = add(&mut graph, NodeKind::Add);
    let template = graph.node(seed).unwrap().clone();
    let first = NodeId::MAX - MAX_NODES as NodeId;
    graph.nodes = (0..MAX_NODES)
        .map(|index| {
            let mut node = template.clone();
            node.id = first + index as NodeId;
            if index != 0 {
                node.inputs.insert("a".into(), node.id - 1);
            }
            node
        })
        .collect();
    graph.next_id = NodeId::MAX;
    assert_eq!(graph.topological_order().unwrap().len(), MAX_NODES);
    graph.nodes[0].inputs.insert("a".into(), NodeId::MAX - 1);
    graph.nodes.reverse();
    let error =
        assert_rejected_without_evaluation(&graph, &format!("循環経路（{MAX_NODES}ノード）"));
    assert!(error.contains(&format!("#{first} → #{}", first + 1)));
    assert!(error.ends_with(" → …"));
    assert!(error.len() < 400, "error must remain bounded");
}

#[test]
fn local_explicit_iteration_is_legal_but_feedback_wiring_is_not() {
    let mut graph = Graph::default();
    let repeat = add(&mut graph, NodeKind::IterationRepeat);
    let until = add(&mut graph, NodeKind::IterationUntil);
    let history = add(&mut graph, NodeKind::IterationHistory);
    for id in [repeat, until, history] {
        let node = graph.node_mut(id).unwrap();
        node.params.insert("start".into(), 2.);
        node.params.insert("steps".into(), 3.);
        node.params.insert("time_ms".into(), 2000.);
        node.script = if id == until {
            "x".into()
        } else {
            "x + 1".into()
        };
    }
    assert!(graph.validate().is_ok());
    let result = Evaluator::default().evaluate(&graph, &|| false);
    let values = |id| {
        result.outputs[&id]
            .as_ref()
            .unwrap()
            .branches
            .values()
            .flatten()
            .map(|value| value.number().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(values(repeat), [5.]);
    assert_eq!(values(until), [2.]);
    assert_eq!(values(history), [2., 3., 4., 5.]);
    let before = graph.clone();
    assert!(graph.connect(repeat, repeat, "start").is_err());
    assert_eq!(graph, before);
}

// Regression: remote sources resolve by name in one pass; duplicate or blank names publish nothing.
#[test]
fn remote_sources_ignore_duplicate_and_blank_sender_names() {
    use nodes::remote_nodes;
    let mut graph = Graph::default();
    let value = add(&mut graph, NodeKind::Number);
    let shared = add(&mut graph, NodeKind::RemoteSend);
    let twin = add(&mut graph, NodeKind::RemoteSend);
    let solo = add(&mut graph, NodeKind::RemoteSend);
    let blank = add(&mut graph, NodeKind::RemoteReceive);
    let unique = add(&mut graph, NodeKind::RemoteReceive);
    let duplicated = add(&mut graph, NodeKind::RemoteReceive);
    graph
        .connect(value, shared, remote_nodes::VALUE_KEY)
        .unwrap();
    graph.connect(value, solo, remote_nodes::VALUE_KEY).unwrap();
    graph.node_mut(shared).unwrap().script = "a".into();
    graph.node_mut(twin).unwrap().script = "a".into();
    graph.node_mut(solo).unwrap().script = "b".into();
    graph.node_mut(duplicated).unwrap().script = "a".into();
    graph.node_mut(unique).unwrap().script = "b".into();
    graph.node_mut(blank).unwrap().script = "  ".into();

    let sources = remote_nodes::sources(&graph);
    assert_eq!(sources.get(&unique), Some(&value));
    assert!(!sources.contains_key(&duplicated));
    assert!(!sources.contains_key(&blank));
}
