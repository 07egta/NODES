//! Small asymmetric endpoint-routing witness for the existing tagged graph.
//! Do not infer native multi-output kernel support from this adapter test.
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::{PortEvaluation, PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT, Z_PORT};
use nodes::persistence::Project;

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn point(graph: &mut Graph, xyz: [f64; 3]) -> NodeId {
    let id = add(graph, NodeKind::Point);
    let node = graph.node_mut(id).unwrap();
    for (key, value) in ["x", "y", "z"].into_iter().zip(xyz) {
        node.params.insert(key.into(), value);
    }
    id
}

fn axes(node: NodeId) -> [PortRef; 3] {
    [X_PORT, Y_PORT, Z_PORT].map(|port| PortRef { node, port })
}

fn assert_value(result: &PortEvaluation, endpoint: PortRef, value: Value) {
    assert_eq!(
        result.outputs[&endpoint].as_ref().unwrap(),
        &Tree::single(value),
        "wrong endpoint value: {endpoint:?}"
    );
}

fn assert_numbers(result: &PortEvaluation, expected: &[(NodeId, f64)]) {
    assert!(!result.cancelled);
    for &(id, value) in expected {
        assert_value(result, PortRef::primary(id), Value::Number(value));
    }
}

#[test]
fn asymmetric_input_slots_and_repeated_sources_route_by_complete_endpoint() {
    let mut graph = Graph::default();
    let p = point(&mut graph, [13., -7., 41.]);
    let q = point(&mut graph, [101., 103., 107.]);
    let forward = add(&mut graph, NodeKind::Subtract);
    let reverse = add(&mut graph, NodeKind::Subtract);
    let repeated = add(&mut graph, NodeKind::Subtract);
    let cross_node = add(&mut graph, NodeKind::Subtract);
    let geometry = add(&mut graph, NodeKind::Reroute);
    let [x, y, z] = axes(p);
    let [qx, qy, qz] = axes(q);

    let mut doc = PortProject::from_legacy(Project::new("directed routes", graph)).unwrap();
    // Deliberately interleave destinations and connect B before A. A+B would
    // hide an A/B swap, whereas these signed differences expose it.
    for (from, to, input) in [
        (y, forward, "b"),
        (x, reverse, "b"),
        (x, repeated, "b"),
        (qx, cross_node, "a"),
        (PortRef::primary(p), geometry, "value"),
        (x, forward, "a"),
        (y, reverse, "a"),
        (x, repeated, "a"),
        (x, cross_node, "b"),
    ] {
        doc.connect(from, to, input).unwrap();
    }
    let before = doc.wires.clone();
    let mut evaluator = PortEvaluator::default();
    for _ in 0..2 {
        let out = evaluator.evaluate_safe(&doc, &[], &|| false).unwrap();
        assert_numbers(
            &out,
            &[
                (forward, 20.),
                (reverse, -20.),
                (repeated, 0.),
                (cross_node, 88.),
            ],
        );
        assert_value(&out, x, Value::Number(13.));
        assert_value(&out, y, Value::Number(-7.));
        assert_value(&out, qx, Value::Number(101.));
        assert_value(
            &out,
            PortRef::primary(geometry),
            Value::Point([13., -7., 41.]),
        );
        for unused in [z, qy, qz] {
            assert!(!out.outputs.contains_key(&unused));
            assert!(!out.timings.contains_key(&unused));
        }
        assert_eq!(doc.wires, before);
    }
}

#[test]
fn last_consumer_disconnect_and_reconnect_do_not_leak_old_output_values() {
    let mut graph = Graph::default();
    let source = point(&mut graph, [13., -7., 41.]);
    let changing = add(&mut graph, NodeKind::Subtract);
    let sibling = add(&mut graph, NodeKind::Subtract);
    graph
        .node_mut(changing)
        .unwrap()
        .params
        .insert("b".into(), 5.);
    graph
        .node_mut(sibling)
        .unwrap()
        .params
        .insert("b".into(), 2.);
    let [x, y, z] = axes(source);
    let mut doc = PortProject::from_legacy(Project::new("last consumer", graph)).unwrap();
    doc.connect(x, changing, "a").unwrap();
    doc.connect(y, changing, "b").unwrap();
    doc.connect(x, sibling, "a").unwrap();

    let mut evaluator = PortEvaluator::default();
    let mut check = |doc: &PortProject, requested: &[PortRef], expected, absent: &[PortRef]| {
        let warm = evaluator.evaluate_safe(doc, requested, &|| false).unwrap();
        let cold = PortEvaluator::default()
            .evaluate_safe(doc, requested, &|| false)
            .unwrap();
        assert_numbers(&warm, &[(changing, expected), (sibling, 11.)]);
        assert_value(&warm, x, Value::Number(13.));
        assert_eq!(warm.outputs, cold.outputs);
        for port in absent {
            assert!(!warm.outputs.contains_key(port));
            assert!(!warm.timings.contains_key(port));
        }
        warm
    };

    check(&doc, &[], 20., &[z]);
    assert!(
        doc.replace_input_wire(Some(y), None, changing, "b")
            .unwrap()
    );
    check(&doc, &[], 8., &[y, z]); // Authored B default, not stale Y.
    let visible = check(&doc, &[y], 8., &[z]);
    assert_value(&visible, y, Value::Number(-7.));
    check(&doc, &[], 8., &[y, z]);

    doc.connect(z, changing, "b").unwrap();
    let connected = check(&doc, &[], -28., &[y]);
    assert_value(&connected, z, Value::Number(41.));
    // The original X fan-out survives when B changes to another X wire.
    assert!(
        doc.replace_input_wire(Some(z), Some(x), changing, "b")
            .unwrap()
    );
    check(&doc, &[], 0., &[y, z]);
    assert!(
        doc.replace_input_wire(Some(x), Some(y), changing, "b")
            .unwrap()
    );
    check(&doc, &[], 20., &[z]);
}
