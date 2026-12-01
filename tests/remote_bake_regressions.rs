use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{Project, decode_project};

fn pair() -> (Graph, NodeId, NodeId, NodeId) {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    graph
        .node_mut(number)
        .unwrap()
        .params
        .insert("value".into(), 5.);
    let send = graph.add(NodeKind::RemoteSend, [0.; 2]).unwrap();
    let recv = graph.add(NodeKind::RemoteReceive, [0.; 2]).unwrap();
    for node in [send, recv] {
        graph.node_mut(node).unwrap().script = "slot-a".into();
    }
    graph.connect(number, send, "value").unwrap();
    let baseline = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(baseline.outputs[&recv], Ok(scalar(5.)));
    (graph, number, send, recv)
}

fn scalar(n: f64) -> Tree {
    Tree::single(Value::Number(n))
}

fn reload(graph: Graph) -> Graph {
    let bytes = serde_json::to_vec(&Project::new("Remote Bake repro", graph)).unwrap();
    decode_project(&bytes).unwrap().graph
}

#[test]
fn baked_receive_uses_frozen_value_after_save_reload_and_then_resumes() {
    let (mut graph, source, _send, recv) = pair();
    let mut evaluator = Evaluator::default();
    assert_eq!(
        evaluator.evaluate(&graph, &|| false).outputs[&recv],
        Ok(scalar(5.))
    );

    graph.bake_node(recv, &scalar(41.)).unwrap();
    let mut graph = reload(graph);
    graph
        .node_mut(source)
        .unwrap()
        .params
        .insert("value".into(), 7.);
    assert_eq!(
        evaluator.evaluate(&graph, &|| false).outputs[&recv],
        Ok(scalar(41.))
    );

    graph.unbake_node(recv).unwrap();
    assert_eq!(
        evaluator.evaluate(&graph, &|| false).outputs[&recv],
        Ok(scalar(7.))
    );
}

#[test]
fn baked_send_publishes_stored_tree_until_unfixed_with_no_stale_cache() {
    let (mut graph, source, send, recv) = pair();
    let mut evaluator = Evaluator::default();
    assert_eq!(
        evaluator.evaluate(&graph, &|| false).outputs[&recv],
        Ok(scalar(5.))
    );
    let frozen = Tree {
        branches: [
            (vec![2, 4], vec![Value::Number(19.), Value::Number(-0.)]),
            (vec![8], vec![]),
        ]
        .into(),
    };
    graph.bake_node(send, &frozen).unwrap();
    graph = reload(graph);
    assert!(!graph.node(send).unwrap().inputs.contains_key("value"));

    let fixed = evaluator.evaluate(&graph, &|| false);
    for id in [send, recv] {
        assert_eq!(fixed.outputs[&id], Ok(frozen.clone()));
        let values = &fixed.outputs[&id].as_ref().unwrap().branches[&vec![2, 4]];
        assert!(values[1].number().unwrap().is_sign_negative());
    }
    graph
        .node_mut(source)
        .unwrap()
        .params
        .insert("value".into(), 9.);
    let edited = evaluator.evaluate(&graph, &|| false);
    assert!(edited.node_timings[&recv].cached);
    assert_eq!(edited.outputs[&recv], Ok(frozen));

    graph.unbake_node(send).unwrap();
    let live = evaluator.evaluate(&graph, &|| false);
    for id in [send, recv] {
        assert_eq!(live.outputs[&id], Ok(scalar(9.)));
    }
    assert!(!live.node_timings[&recv].cached);
}

#[test]
fn fixed_receiver_breaks_hidden_cycle_but_unbake_rolls_back_real_cycle() {
    let (mut graph, _source, send, recv) = pair();
    assert!(graph.connect(recv, send, "value").is_err());

    graph.bake_node(recv, &scalar(41.)).unwrap();
    graph.connect(recv, send, "value").unwrap();
    let mut graph = reload(graph);
    assert_eq!(
        Evaluator::default().evaluate(&graph, &|| false).outputs[&send],
        Ok(scalar(41.))
    );

    let snapshot = graph.clone();
    assert!(graph.unbake_node(recv).is_err());
    assert_eq!(graph, snapshot);
    let result = Evaluator::default().evaluate(&graph, &|| false);
    for id in [send, recv] {
        assert_eq!(result.outputs[&id], Ok(scalar(41.)));
    }
}

#[test]
fn disabling_and_reenabling_a_fixed_sender_invalidates_receiver_cache() {
    let (mut graph, _source, send, recv) = pair();
    graph.bake_node(send, &scalar(19.)).unwrap();
    let mut evaluator = Evaluator::default();
    assert_eq!(
        evaluator.evaluate(&graph, &|| false).outputs[&recv],
        Ok(scalar(19.))
    );

    graph.node_mut(send).unwrap().off = true;
    assert_eq!(
        evaluator.evaluate(&graph, &|| false).outputs[&recv],
        Ok(Tree::default())
    );
    graph.node_mut(send).unwrap().off = false;
    assert_eq!(
        evaluator.evaluate(&graph, &|| false).outputs[&recv],
        Ok(scalar(19.))
    );
}
