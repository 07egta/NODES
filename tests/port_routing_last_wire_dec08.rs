//! Mixed-kind sequential adapter ID reuse in a historical high-ID graph.
//! The ordinary routing and same-kind high-ID lifecycle have separate tests.

use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT, Z_PORT,
};
use nodes::persistence::Project;
use std::collections::BTreeMap;

fn numbers(values: &[f64]) -> Tree {
    Tree {
        branches: BTreeMap::from([(vec![0], values.iter().copied().map(Value::Number).collect())]),
    }
}

fn check(
    evaluator: &mut PortEvaluator,
    doc: &PortProject,
    requested: &[PortRef],
    expected: &[(PortRef, f64)],
    absent: &[PortRef],
) {
    let warm = evaluator.evaluate_safe(doc, requested, &|| false).unwrap();
    let cold = PortEvaluator::default()
        .evaluate_safe(doc, requested, &|| false)
        .unwrap();
    assert!(!warm.cancelled && !cold.cancelled);
    assert_eq!(warm.outputs, cold.outputs);
    for &(port, number) in expected {
        assert_eq!(
            warm.outputs[&port].as_ref().unwrap(),
            &Tree::single(Value::Number(number)),
            "wrong value or tree at {port:?}"
        );
        assert!(warm.timings.contains_key(&port));
    }
    for port in absent {
        assert!(!warm.outputs.contains_key(port), "stale output {port:?}");
        assert!(!warm.timings.contains_key(port), "stale timing {port:?}");
    }
}

#[test]
fn high_id_sequential_slot_reused_by_point_and_dispatch_adapters() {
    let mut graph = Graph {
        next_id: (1_u64 << 63) + 1,
        ..Default::default()
    };
    let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let list = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let mask = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let dispatch = graph.add(NodeKind::SetDispatch, [0., 0.]).unwrap();
    let relay = graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    let subtract = graph.add(NodeKind::Subtract, [0., 0.]).unwrap();
    graph.node_mut(point).unwrap().params.insert("x".into(), 3.);
    graph.bake_node(list, &numbers(&[11., 20.])).unwrap();
    graph.bake_node(mask, &numbers(&[1., 0.])).unwrap();
    graph
        .node_mut(dispatch)
        .unwrap()
        .params
        .insert("side".into(), 1.);
    graph
        .node_mut(subtract)
        .unwrap()
        .params
        .insert("b".into(), 5.);
    let [x, y, z] = [X_PORT, Y_PORT, Z_PORT].map(|port| PortRef { node: point, port });
    let [a, b] = [DISPATCH_A_PORT, DISPATCH_B_PORT].map(|port| PortRef {
        node: dispatch,
        port,
    });
    assert_eq!(x.port, a.port);
    let primary = PortRef::primary(dispatch);
    let sink = PortRef::primary(subtract);
    let r = PortRef::primary(relay);
    let mut doc = PortProject::from_legacy(Project::new("mixed high ID routes", graph)).unwrap();
    for (source, target, key) in [
        (PortRef::primary(list), dispatch, "list"),
        (PortRef::primary(mask), dispatch, "pattern"),
        (b, relay, "value"),
        (b, subtract, "a"),
    ] {
        doc.connect(source, target, key).unwrap();
    }

    let mut evaluator = PortEvaluator::default();
    let base = [(primary, 20.), (b, 20.), (r, 20.), (sink, 15.)];
    let unused = [x, y, z, a];
    check(&mut evaluator, &doc, &[], &base, &unused);
    let wires = doc.wires.clone();

    // X and A are both sorted before B. In sequential fallback each
    // occupies the same first transient ID, but they have different kinds
    // and inputs (PointComponent vs SetDispatch), despite local PortId 1.
    // Keep the requested set cardinality unchanged during substitution.
    for (requested, value, other) in [(x, 3., a), (a, 11., x), (x, 3., a)] {
        let expected = [(requested, value), base[0], base[1], base[2], base[3]];
        check(
            &mut evaluator,
            &doc,
            &[requested, requested],
            &expected,
            &[other, y, z],
        );
    }
    check(&mut evaluator, &doc, &[], &base, &unused);
    assert_eq!(doc.wires, wires);

    // A wired endpoint must take precedence over stale requested-adapter
    // identity. B continues to feed the sibling consumer throughout.
    assert!(
        doc.replace_input_wire(Some(b), Some(x), subtract, "a")
            .unwrap()
    );
    check(
        &mut evaluator,
        &doc,
        &[],
        &[(x, 3.), (primary, 20.), (b, 20.), (r, 20.), (sink, -2.)],
        &[a, y, z],
    );
    assert!(
        doc.replace_input_wire(Some(x), Some(a), subtract, "a")
            .unwrap()
    );
    check(
        &mut evaluator,
        &doc,
        &[],
        &[(a, 11.), (primary, 20.), (b, 20.), (r, 20.), (sink, 6.)],
        &[x, y, z],
    );
    assert!(
        doc.replace_input_wire(Some(a), Some(b), subtract, "a")
            .unwrap()
    );
    check(&mut evaluator, &doc, &[], &base, &unused);
    assert_eq!(doc.wires, wires);
}
