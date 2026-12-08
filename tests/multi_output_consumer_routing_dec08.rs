//! Regression witnesses for consumer routing in the existing tagged PortProject.
//! Use hand-calculated, asymmetric values and the public connect/edit APIs.
//! This is not a test of the pending native PortGraph or desktop migration.
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluation, PortEvaluator, PortProject, PortRef, X_PORT,
    Y_PORT, Z_PORT,
};
use nodes::persistence::Project;
use std::collections::BTreeMap;

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn point(graph: &mut Graph, xyz: [f64; 3]) -> NodeId {
    let id = add(graph, NodeKind::Point);
    for (key, value) in ["x", "y", "z"].into_iter().zip(xyz) {
        graph.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    id
}

fn set(graph: &mut Graph, node: NodeId, key: &str, value: f64) {
    graph
        .node_mut(node)
        .unwrap()
        .params
        .insert(key.into(), value);
}

fn port(node: NodeId, port: u32) -> PortRef {
    PortRef { node, port }
}

fn numbers(values: &[f64]) -> Tree {
    Tree {
        branches: BTreeMap::from([(vec![0], values.iter().copied().map(Value::Number).collect())]),
    }
}

fn evaluate(
    evaluator: &mut PortEvaluator,
    doc: &PortProject,
    requested: &[PortRef],
) -> PortEvaluation {
    let result = evaluator.evaluate_safe(doc, requested, &|| false).unwrap();
    assert!(!result.cancelled);
    result
}

fn assert_numbers(result: &PortEvaluation, endpoint: PortRef, expected: &[f64]) {
    let tree = result.outputs[&endpoint].as_ref().unwrap();
    assert_eq!(tree.branches.len(), 1, "{endpoint:?}");
    let (path, values) = tree.branches.iter().next().unwrap();
    assert_eq!(path.as_slice(), &[0], "{endpoint:?}");
    let actual: Vec<_> = values.iter().map(|value| value.number().unwrap()).collect();
    assert_eq!(actual.as_slice(), expected, "{endpoint:?}");
}

fn assert_absent(result: &PortEvaluation, endpoint: PortRef) {
    assert!(!result.outputs.contains_key(&endpoint), "{endpoint:?}");
    assert!(!result.timings.contains_key(&endpoint), "{endpoint:?}");
}

#[test]
fn xyz_routes_by_full_endpoint_and_consumer_input_not_wire_order() {
    let mut graph = Graph::default();
    let p = point(&mut graph, [13., -7., 29.]);
    let q = point(&mut graph, [101., 17., -5.]);
    let forward = add(&mut graph, NodeKind::Subtract);
    let reverse = add(&mut graph, NodeKind::Subtract);
    let product = add(&mut graph, NodeKind::Multiply);
    let relay = add(&mut graph, NodeKind::Reroute);
    set(&mut graph, forward, "b", 3.);
    let [x, y, z] = [X_PORT, Y_PORT, Z_PORT].map(|id| port(p, id));
    let [qx, qy, qz] = [X_PORT, Y_PORT, Z_PORT].map(|id| port(q, id));
    let mut doc = PortProject::from_legacy(Project::new("XYZ consumer routing", graph)).unwrap();

    // Insert B before A, interleave consumers, and reuse X on multiple wires.
    // Both point producers use the same local X port ID.
    for (source, target, input) in [
        (y, forward, "b"),
        (qx, product, "b"),
        (x, reverse, "b"),
        (y, relay, "value"),
        (x, product, "a"),
        (y, reverse, "a"),
        (x, forward, "a"),
    ] {
        doc.connect(source, target, input).unwrap();
    }
    let mut evaluator = PortEvaluator::default();
    let cold = evaluate(&mut evaluator, &doc, &[]);
    for (endpoint, expected) in [
        (x, 13.),
        (y, -7.),
        (qx, 101.),
        (PortRef::primary(forward), 20.),
        (PortRef::primary(reverse), -20.),
        (PortRef::primary(product), 1313.),
        (PortRef::primary(relay), -7.),
    ] {
        assert_numbers(&cold, endpoint, &[expected]);
    }
    for unused in [z, qy, qz] {
        assert_absent(&cold, unused);
    }

    let demand = evaluate(&mut evaluator, &doc, &[qy, z, z]);
    assert_numbers(&demand, z, &[29.]);
    assert_numbers(&demand, qy, &[17.]);
    assert_numbers(&demand, PortRef::primary(forward), &[20.]);
    assert_numbers(&demand, PortRef::primary(product), &[1313.]);
    assert_absent(&demand, qz);
    let released = evaluate(&mut evaluator, &doc, &[]);
    assert_absent(&released, z);
    assert_absent(&released, qy);

    // Rewire exactly one operand to an already fanned-out endpoint.
    assert!(
        doc.replace_input_wire(Some(y), Some(x), forward, "b")
            .unwrap()
    );
    let rewired = evaluate(&mut evaluator, &doc, &[]);
    assert_numbers(&rewired, PortRef::primary(forward), &[0.]);
    assert_numbers(&rewired, PortRef::primary(reverse), &[-20.]);
    assert_numbers(&rewired, PortRef::primary(product), &[1313.]);
    assert_numbers(&rewired, PortRef::primary(relay), &[-7.]);

    // The removed input returns to its authored fallback; no stale Y or X.
    assert!(
        doc.replace_input_wire(Some(x), None, forward, "b")
            .unwrap()
    );
    let disconnected = evaluate(&mut evaluator, &doc, &[]);
    assert_numbers(&disconnected, PortRef::primary(forward), &[10.]);
    assert_numbers(&disconnected, PortRef::primary(reverse), &[-20.]);
    assert_numbers(&disconnected, PortRef::primary(product), &[1313.]);
    assert_numbers(&disconnected, PortRef::primary(relay), &[-7.]);
}

#[test]
fn dispatch_named_b_is_absent_until_requested_or_wired_and_releases_again() {
    let mut graph = Graph::default();
    let list = add(&mut graph, NodeKind::Number);
    let mask = add(&mut graph, NodeKind::Number);
    let dispatch = add(&mut graph, NodeKind::SetDispatch);
    let delta = add(&mut graph, NodeKind::Subtract);
    let inverse = add(&mut graph, NodeKind::Subtract);
    let relay = add(&mut graph, NodeKind::Reroute);
    graph
        .bake_node(list, &numbers(&[11., 20., 31., 47.]))
        .unwrap();
    graph.bake_node(mask, &numbers(&[1., 0.])).unwrap();
    set(&mut graph, dispatch, "side", 1.);
    set(&mut graph, delta, "b", 5.);
    set(&mut graph, inverse, "a", 100.);
    let a = port(dispatch, DISPATCH_A_PORT);
    let b = port(dispatch, DISPATCH_B_PORT);
    let primary = PortRef::primary(dispatch);
    let mut doc = PortProject::from_legacy(Project::new("Dispatch consumer routing", graph)).unwrap();
    for (source, target, input) in [
        (PortRef::primary(list), dispatch, "list"),
        (PortRef::primary(mask), dispatch, "pattern"),
        (a, delta, "a"),
        (a, inverse, "b"),
        (a, relay, "value"),
    ] {
        doc.connect(source, target, input).unwrap();
    }
    let mut evaluator = PortEvaluator::default();
    let initial = evaluate(&mut evaluator, &doc, &[]);
    assert_numbers(&initial, a, &[11., 31.]);
    // The primary selector happens to return B values, but it is not B.
    assert_numbers(&initial, primary, &[20., 47.]);
    assert_absent(&initial, b);
    assert_numbers(&initial, PortRef::primary(delta), &[6., 26.]);
    assert_numbers(&initial, PortRef::primary(inverse), &[89., 69.]);
    assert_numbers(&initial, PortRef::primary(relay), &[11., 31.]);

    let before = doc.wires.clone();
    let requested = evaluate(&mut evaluator, &doc, &[b, b]);
    assert_numbers(&requested, b, &[20., 47.]);
    assert_numbers(&requested, PortRef::primary(delta), &[6., 26.]);
    assert_eq!(doc.wires, before);

    // Both named lanes now feed both ordered operands of different consumers.
    doc.connect(b, inverse, "a").unwrap();
    doc.connect(b, delta, "b").unwrap();
    let simultaneous = evaluate(&mut evaluator, &doc, &[]);
    assert_numbers(&simultaneous, a, &[11., 31.]);
    assert_numbers(&simultaneous, b, &[20., 47.]);
    assert_numbers(&simultaneous, PortRef::primary(delta), &[-9., -16.]);
    assert_numbers(&simultaneous, PortRef::primary(inverse), &[9., 16.]);
    assert_numbers(&simultaneous, PortRef::primary(relay), &[11., 31.]);

    assert!(
        doc.replace_input_wire(Some(b), Some(a), delta, "b")
            .unwrap()
    );
    let one_b_wire = evaluate(&mut evaluator, &doc, &[]);
    assert_numbers(&one_b_wire, PortRef::primary(delta), &[0., 0.]);
    assert_numbers(&one_b_wire, PortRef::primary(inverse), &[9., 16.]);
    assert_numbers(&one_b_wire, b, &[20., 47.]);

    assert!(
        doc.replace_input_wire(Some(b), None, inverse, "a")
            .unwrap()
    );
    let released = evaluate(&mut evaluator, &doc, &[]);
    assert_absent(&released, b);
    assert_numbers(&released, primary, &[20., 47.]);
    assert_numbers(&released, PortRef::primary(delta), &[0., 0.]);
    assert_numbers(&released, PortRef::primary(inverse), &[89., 69.]);
    assert_numbers(&released, PortRef::primary(relay), &[11., 31.]);

    // Compare the edited document against a cold evaluator too, so retained
    // adapter-cache entries cannot disguise a bad final wire route.
    let fresh = evaluate(&mut PortEvaluator::default(), &doc, &[]);
    assert_absent(&fresh, b);
    assert_numbers(&fresh, primary, &[20., 47.]);
    assert_numbers(&fresh, PortRef::primary(delta), &[0., 0.]);
    assert_numbers(&fresh, PortRef::primary(inverse), &[89., 69.]);
    assert_numbers(&fresh, PortRef::primary(relay), &[11., 31.]);
}
