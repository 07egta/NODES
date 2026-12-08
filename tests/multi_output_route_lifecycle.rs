//! Routing regression for the existing explicit-endpoint adapter, not native port evaluation.
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluation, PortEvaluator, PortProject, PortRef,
};
use nodes::persistence::Project;
use std::collections::BTreeMap;

fn numbers(values: &[f64]) -> Tree {
    Tree {
        branches: BTreeMap::from([(vec![0], values.iter().copied().map(Value::Number).collect())]),
    }
}

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn assert_numbers(result: &PortEvaluation, port: PortRef, expected: &[f64]) {
    assert_eq!(
        result.outputs[&port].as_ref().unwrap(),
        &numbers(expected),
        "endpoint {port:?}"
    );
}

#[test]
fn named_output_lifecycle_preserves_values_across_fanout_and_rewires() {
    let mut graph = Graph::default();
    let left_items = add(&mut graph, NodeKind::Number);
    let right_items = add(&mut graph, NodeKind::Number);
    let pattern = add(&mut graph, NodeKind::Number);
    let left = add(&mut graph, NodeKind::SetDispatch);
    let right = add(&mut graph, NodeKind::SetDispatch);
    let left_sink = add(&mut graph, NodeKind::Reroute);
    let right_sink = add(&mut graph, NodeKind::Reroute);
    let subtract = add(&mut graph, NodeKind::Subtract);
    for (node, values) in [
        (left_items, &[11., 41., 13., 47.][..]),
        (right_items, &[101., 401., 103., 409.][..]),
        (pattern, &[1., 0.][..]),
    ] {
        graph.bake_node(node, &numbers(values)).unwrap();
    }
    for node in [left, right] {
        graph
            .node_mut(node)
            .unwrap()
            .params
            .insert("side".into(), 0.);
    }
    let defaults = &mut graph.node_mut(subtract).unwrap().params;
    defaults.insert("a".into(), 500.);
    defaults.insert("b".into(), 7.);

    let [left_a, left_b, right_a, right_b] = [
        (left, DISPATCH_A_PORT),
        (left, DISPATCH_B_PORT),
        (right, DISPATCH_A_PORT),
        (right, DISPATCH_B_PORT),
    ]
    .map(|(node, port)| PortRef { node, port });
    let mut doc = PortProject::from_legacy(Project::new("Dispatch route lifecycle", graph)).unwrap();
    for (source, target, input) in [
        (PortRef::primary(left_items), left, "list"),
        (PortRef::primary(right_items), right, "list"),
        (PortRef::primary(pattern), left, "pattern"),
        (PortRef::primary(pattern), right, "pattern"),
        (left_a, left_sink, "value"),
        (left_a, subtract, "a"),
        (right_b, right_sink, "value"),
    ] {
        doc.connect(source, target, input).unwrap();
    }

    // Both Dispatch nodes have identical numeric port IDs, but deliberately
    // different values. Every oracle below is literal, independent of the
    // routing implementation. Subtraction also exposes input-slot swaps.
    let mut evaluator = PortEvaluator::default();
    let mut check = |doc: &PortProject, difference: &[f64], visible: [bool; 2], req: &[PortRef]| {
        let before = doc.encode().unwrap();
        let result = evaluator.evaluate_safe(doc, req, &|| false).unwrap();
        assert!(!result.cancelled);
        for (port, expected) in [
            (PortRef::primary(left), &[11., 13.][..]),
            (PortRef::primary(right), &[101., 103.][..]),
            (left_a, &[11., 13.][..]),
            (right_b, &[401., 409.][..]),
            (PortRef::primary(left_sink), &[11., 13.][..]),
            (PortRef::primary(right_sink), &[401., 409.][..]),
            (PortRef::primary(subtract), difference),
        ] {
            assert_numbers(&result, port, expected);
        }
        for (port, expected, present) in [
            (left_b, &[41., 47.][..], visible[0]),
            (right_a, &[101., 103.][..], visible[1]),
        ] {
            if present {
                assert_numbers(&result, port, expected);
            } else {
                assert!(!result.outputs.contains_key(&port), "unused {port:?}");
            }
        }
        // A new evaluator must agree with the reused evaluator after every
        // route edit, even when transient adapter identities are reused.
        let fresh = PortEvaluator::default()
            .evaluate_safe(doc, req, &|| false)
            .unwrap();
        assert!(!fresh.cancelled);
        assert_eq!(result.outputs, fresh.outputs);
        assert_eq!(doc.encode().unwrap(), before);
    };

    // A fans out to two consumers; left B and right A have no wire.
    check(&doc, &[4., 6.], [false, false], &[]);
    // Inspecting unused outputs (including a duplicate request) must not
    // redirect any wire, or leave a named output materialized after release.
    check(&doc, &[4., 6.], [true, true], &[right_a, left_b, left_b]);
    check(&doc, &[4., 6.], [false, false], &[]);

    // A and B feed different input slots of the same downstream operation.
    doc.connect(left_b, subtract, "b").unwrap();
    check(&doc, &[-30., -34.], [true, false], &[]);
    assert!(
        doc.replace_input_wire(Some(left_a), Some(left_b), subtract, "a")
            .unwrap()
    );
    check(&doc, &[0., 0.], [true, false], &[]);
    assert!(
        doc.replace_input_wire(Some(left_b), Some(left_a), subtract, "b")
            .unwrap()
    );
    check(&doc, &[30., 34.], [true, false], &[]);

    // Same PortId, different NodeId: the right B now fans out and left B
    // loses its last consumer. Neither unaffected sink may change.
    assert!(
        doc.replace_input_wire(Some(left_b), Some(right_b), subtract, "a")
            .unwrap()
    );
    check(&doc, &[390., 396.], [false, false], &[]);
    check(&doc, &[390., 396.], [true, false], &[left_b]);
    check(&doc, &[390., 396.], [false, false], &[]);

    // Disconnect only the authored slot; the default and other wires survive.
    assert!(
        doc.replace_input_wire(Some(left_a), None, subtract, "b")
            .unwrap()
    );
    check(&doc, &[394., 402.], [false, false], &[]);
    assert!(
        doc.replace_input_wire(Some(right_b), Some(left_b), subtract, "a")
            .unwrap()
    );
    check(&doc, &[34., 40.], [true, false], &[]);
    assert!(
        doc.replace_input_wire(Some(left_b), None, subtract, "a")
            .unwrap()
    );
    check(&doc, &[493.], [false, false], &[]);
    check(&doc, &[493.], [true, true], &[left_b, right_a]);
    check(&doc, &[493.], [false, false], &[]);
}
