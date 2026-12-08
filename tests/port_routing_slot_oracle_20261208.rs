//! Independent routing oracle: noncommutative input slots, fan-out and unused endpoints.
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluation, PortEvaluator, PortProject, PortRef, X_PORT,
    Y_PORT, Z_PORT,
};
use nodes::persistence::Project;

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0.; 2]).unwrap()
}

fn param(graph: &mut Graph, id: NodeId, key: &str, value: f64) {
    graph.node_mut(id).unwrap().params.insert(key.into(), value);
}

fn endpoint(node: NodeId, port: u32) -> PortRef {
    PortRef { node, port }
}

fn assert_number(result: &PortEvaluation, port: PortRef, expected: f64) {
    assert!(!result.cancelled);
    assert_eq!(
        result.outputs[&port].as_ref().unwrap(),
        &Tree::single(Value::Number(expected)),
        "wrong value at {port:?}"
    );
}

fn assert_consumers(result: &PortEvaluation, expected: &[(NodeId, f64)]) {
    for &(node, value) in expected {
        assert_number(result, PortRef::primary(node), value);
    }
}

#[test]
fn xyz_slots_are_ordered_and_rewire_does_not_change_other_consumers() {
    // Reverse insertion order without changing the authored input slots.
    // Subtraction (unlike addition) detects accidental input permutation.
    for reverse in [false, true] {
        let mut graph = Graph::default();
        let p = add(&mut graph, NodeKind::Point);
        let q = add(&mut graph, NodeKind::Point);
        for (node, xyz) in [(p, [7., -13., 29.]), (q, [41., 53., 67.])] {
            for (key, value) in ["x", "y", "z"].into_iter().zip(xyz) {
                param(&mut graph, node, key, value);
            }
        }
        let ab = add(&mut graph, NodeKind::Subtract);
        let ba = add(&mut graph, NodeKind::Subtract);
        let xx = add(&mut graph, NodeKind::Subtract);
        let cross = add(&mut graph, NodeKind::Subtract);
        let echo = add(&mut graph, NodeKind::Reroute);
        let tail = add(&mut graph, NodeKind::Subtract);
        param(&mut graph, ab, "b", 100.);
        let [x, y, z] = [X_PORT, Y_PORT, Z_PORT].map(|port| endpoint(p, port));
        let other_x = endpoint(q, X_PORT);
        assert_eq!(x.port, other_x.port);
        let mut doc = PortProject::from_legacy(Project::new("routing slots", graph)).unwrap();
        let mut routes = [
            (x, ab, "a"),
            (y, ab, "b"),
            (y, ba, "a"),
            (x, ba, "b"),
            (x, xx, "a"),
            (x, xx, "b"),
            (x, cross, "a"),
            (other_x, cross, "b"),
            (x, echo, "value"),
            (PortRef::primary(ab), tail, "a"),
            (PortRef::primary(ba), tail, "b"),
        ];
        if reverse {
            routes.reverse();
        }
        for (source, target, input) in routes {
            doc.connect(source, target, input).unwrap();
        }
        let mut eval = PortEvaluator::default();
        let cold = eval.evaluate_safe(&doc, &[], &|| false).unwrap();
        let expected = [
            (ab, 20.),
            (ba, -20.),
            (xx, 0.),
            (cross, -34.),
            (echo, 7.),
            (tail, 40.),
        ];
        assert_consumers(&cold, &expected);
        assert_number(&cold, x, 7.);
        assert_number(&cold, y, -13.);
        assert_number(&cold, other_x, 41.);
        assert!(!cold.outputs.contains_key(&z));
        assert!(!cold.outputs.contains_key(&endpoint(q, Y_PORT)));
        assert_eq!(
            cold.outputs[&PortRef::primary(p)].as_ref().unwrap(),
            &Tree::single(Value::Point([7., -13., 29.]))
        );

        // Asking for an unwired output is read-only and must not retarget wires.
        let original = doc.encode().unwrap();
        let visible = eval.evaluate_safe(&doc, &[z, z], &|| false).unwrap();
        assert_number(&visible, z, 29.);
        assert_consumers(&visible, &expected);
        let hidden = eval.evaluate_safe(&doc, &[], &|| false).unwrap();
        assert!(!hidden.outputs.contains_key(&z));
        assert_consumers(&hidden, &expected);
        assert_eq!(doc.encode().unwrap(), original);

        // Replace only ab.b with X; BA still receives Y and X in its own slots.
        assert!(doc.replace_input_wire(Some(y), Some(x), ab, "b").unwrap());
        let rewired = eval.evaluate_safe(&doc, &[], &|| false).unwrap();
        assert_consumers(
            &rewired,
            &[
                (ab, 0.),
                (ba, -20.),
                (xx, 0.),
                (cross, -34.),
                (echo, 7.),
                (tail, 20.),
            ],
        );
        // Disconnecting just that slot restores its authored default, not
        // another output from the same producer or a cached old wire value.
        assert!(doc.replace_input_wire(Some(x), None, ab, "b").unwrap());
        let disconnected = eval.evaluate_safe(&doc, &[], &|| false).unwrap();
        let after = [
            (ab, -93.),
            (ba, -20.),
            (xx, 0.),
            (cross, -34.),
            (echo, 7.),
            (tail, -73.),
        ];
        assert_consumers(&disconnected, &after);
        let reopened = PortProject::decode(&doc.encode().unwrap()).unwrap();
        let fresh = PortEvaluator::default()
            .evaluate_safe(&reopened, &[], &|| false)
            .unwrap();
        assert_consumers(&fresh, &after);
        assert!(!fresh.outputs.contains_key(&z));
    }
}

fn number_list(values: &[f64]) -> Tree {
    Tree {
        branches: [(vec![0], values.iter().copied().map(Value::Number).collect())].into(),
    }
}

#[test]
fn dispatch_named_outputs_feed_both_slots_and_unused_b_is_not_primary() {
    let mut graph = Graph::default();
    let list = add(&mut graph, NodeKind::Number);
    let pattern = add(&mut graph, NodeKind::Number);
    let dispatch = add(&mut graph, NodeKind::SetDispatch);
    let ab = add(&mut graph, NodeKind::Subtract);
    let ba = add(&mut graph, NodeKind::Subtract);
    let aa = add(&mut graph, NodeKind::Subtract);
    graph.bake_node(list, &number_list(&[8., 2.])).unwrap();
    graph.bake_node(pattern, &number_list(&[1., 0.])).unwrap();
    param(&mut graph, dispatch, "side", 0.);
    param(&mut graph, ab, "b", 100.);
    param(&mut graph, ba, "a", -100.);
    let a = endpoint(dispatch, DISPATCH_A_PORT);
    let b = endpoint(dispatch, DISPATCH_B_PORT);
    let primary = PortRef::primary(dispatch);
    let mut doc = PortProject::from_legacy(Project::new("dispatch slots", graph)).unwrap();
    for (source, target, input) in [
        (PortRef::primary(list), dispatch, "list"),
        (PortRef::primary(pattern), dispatch, "pattern"),
        (b, ab, "b"),
        (a, ab, "a"),
        (a, ba, "b"),
        (b, ba, "a"),
        (a, aa, "a"),
        (a, aa, "b"),
    ] {
        doc.connect(source, target, input).unwrap();
    }
    let mut eval = PortEvaluator::default();
    let cold = eval.evaluate_safe(&doc, &[], &|| false).unwrap();
    assert_number(&cold, primary, 8.);
    assert_number(&cold, a, 8.);
    assert_number(&cold, b, 2.);
    assert_consumers(&cold, &[(ab, 6.), (ba, -6.), (aa, 0.)]);

    // Change the legacy selector only: the named A/B consumers must not swap.
    param(&mut doc.project.graph, dispatch, "side", 1.);
    let changed = eval.evaluate_safe(&doc, &[], &|| false).unwrap();
    assert_number(&changed, primary, 2.);
    assert_number(&changed, a, 8.);
    assert_number(&changed, b, 2.);
    assert_consumers(&changed, &[(ab, 6.), (ba, -6.), (aa, 0.)]);

    assert!(doc.replace_input_wire(Some(b), None, ab, "b").unwrap());
    let one = eval.evaluate_safe(&doc, &[], &|| false).unwrap();
    assert_number(&one, b, 2.);
    assert_consumers(&one, &[(ab, -92.), (ba, -6.), (aa, 0.)]);
    assert!(doc.replace_input_wire(Some(b), None, ba, "a").unwrap());
    let none = eval.evaluate_safe(&doc, &[], &|| false).unwrap();
    assert!(!none.outputs.contains_key(&b));
    assert_number(&none, primary, 2.);
    let expected = [(ab, -92.), (ba, -108.), (aa, 0.)];
    assert_consumers(&none, &expected);

    let visible = eval.evaluate_safe(&doc, &[b], &|| false).unwrap();
    assert_number(&visible, b, 2.);
    assert_consumers(&visible, &expected);
    let hidden = eval.evaluate_safe(&doc, &[], &|| false).unwrap();
    assert!(!hidden.outputs.contains_key(&b));
    assert_consumers(&hidden, &expected);
}
