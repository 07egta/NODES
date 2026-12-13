//! Typed payload routing through the existing experimental endpoint bridge.
//! This is not an assertion about the unmerged native evaluator.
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

fn tree(values: Vec<Value>) -> Tree {
    Tree {
        branches: BTreeMap::from([(vec![0], values)]),
    }
}

fn numbers(values: &[f64]) -> Tree {
    tree(values.iter().copied().map(Value::Number).collect())
}

fn points(values: &[[f64; 3]]) -> Tree {
    tree(values.iter().copied().map(Value::Point).collect())
}

fn expect(out: &PortEvaluation, port: PortRef, expected: &Tree) {
    assert_eq!(
        out.outputs.get(&port).unwrap().as_ref().unwrap(),
        expected,
        "wrong payload at {port:?}"
    );
}

#[test]
fn dispatch_point_payloads_and_numeric_axes_remain_distinct_through_fanout() {
    let mut graph = Graph::default();
    let source = add(&mut graph, NodeKind::Point);
    let pattern = add(&mut graph, NodeKind::Number);
    let dispatch = add(&mut graph, NodeKind::SetDispatch);
    let point_sink = add(&mut graph, NodeKind::Reroute);
    let numeric_sink = add(&mut graph, NodeKind::Reroute);
    let left = add(&mut graph, NodeKind::PointComponent);
    let right = add(&mut graph, NodeKind::PointComponent);
    let difference = add(&mut graph, NodeKind::Subtract);

    let p = [
        [2., 11., 101.],
        [5., 17., 103.],
        [7., 23., 107.],
        [13., 31., 109.],
    ];
    graph.bake_node(source, &points(&p)).unwrap();
    graph.bake_node(pattern, &numbers(&[1., 0.])).unwrap();
    for (id, axis) in [(left, 0.), (right, 1.)] {
        graph
            .node_mut(id)
            .unwrap()
            .params
            .insert("axis".into(), axis);
    }
    // Deliberately select B for the legacy primary result. The named A
    // route must still deliver points on the other side.
    graph
        .node_mut(dispatch)
        .unwrap()
        .params
        .insert("side".into(), 1.);

    let mut doc = PortProject::from_legacy(Project::new("typed payload routing", graph)).unwrap();
    let [x, y, z] = [X_PORT, Y_PORT, Z_PORT].map(|port| PortRef { node: source, port });
    let [a, b] = [DISPATCH_A_PORT, DISPATCH_B_PORT].map(|port| PortRef {
        node: dispatch,
        port,
    });
    assert_eq!(x.port, a.port);
    assert_eq!(y.port, b.port);
    for (from, to, key) in [
        (PortRef::primary(source), dispatch, "list"),
        (PortRef::primary(pattern), dispatch, "pattern"),
        (a, point_sink, "value"),
        (a, left, "point"),
        (b, right, "point"),
        (x, numeric_sink, "value"),
        (PortRef::primary(left), difference, "a"),
        (PortRef::primary(right), difference, "b"),
    ] {
        doc.connect(from, to, key).unwrap();
    }

    let a_points = points(&[p[0], p[2]]);
    let b_points = points(&[p[1], p[3]]);
    let x_numbers = numbers(&[2., 5., 7., 13.]);
    let mut engine = PortEvaluator::default();
    let initial = engine.evaluate_safe(&doc, &[], &|| false).unwrap();
    assert!(!initial.cancelled);
    assert!(initial.outputs.values().all(Result::is_ok));
    expect(&initial, PortRef::primary(source), &points(&p));
    expect(&initial, PortRef::primary(dispatch), &b_points);
    expect(&initial, a, &a_points);
    expect(&initial, b, &b_points);
    expect(&initial, PortRef::primary(point_sink), &a_points);
    expect(&initial, x, &x_numbers);
    expect(&initial, PortRef::primary(numeric_sink), &x_numbers);
    expect(&initial, PortRef::primary(left), &numbers(&[2., 7.]));
    expect(&initial, PortRef::primary(right), &numbers(&[17., 31.]));
    expect(
        &initial,
        PortRef::primary(difference),
        &numbers(&[-15., -24.]),
    );
    assert!(!initial.outputs.contains_key(&y));
    assert!(!initial.outputs.contains_key(&z));

    // Replacing the sole B consumer with A leaves B unconnected.
    assert!(
        doc.replace_input_wire(Some(b), Some(a), right, "point")
            .unwrap()
    );
    let rewired = engine.evaluate_safe(&doc, &[], &|| false).unwrap();
    assert!(!rewired.cancelled);
    assert!(rewired.outputs.values().all(Result::is_ok));
    assert!(!rewired.outputs.contains_key(&b));
    assert!(!rewired.outputs.contains_key(&y));
    expect(&rewired, PortRef::primary(dispatch), &b_points);
    expect(&rewired, PortRef::primary(point_sink), &a_points);
    expect(&rewired, PortRef::primary(numeric_sink), &x_numbers);
    expect(&rewired, PortRef::primary(right), &numbers(&[11., 23.]));
    expect(
        &rewired,
        PortRef::primary(difference),
        &numbers(&[-9., -16.]),
    );

    // Observation is not an authored wire. Request an unconnected point
    // payload and two unconnected numeric axes, including duplicate B.
    let observed = engine
        .evaluate_safe(&doc, &[b, z, y, b], &|| false)
        .unwrap();
    assert!(!observed.cancelled);
    expect(&observed, b, &b_points);
    expect(&observed, y, &numbers(&[11., 17., 23., 31.]));
    expect(&observed, z, &numbers(&[101., 103., 107., 109.]));
    expect(&observed, PortRef::primary(point_sink), &a_points);
    expect(&observed, PortRef::primary(numeric_sink), &x_numbers);
    expect(
        &observed,
        PortRef::primary(difference),
        &numbers(&[-9., -16.]),
    );
    let released = engine.evaluate_safe(&doc, &[], &|| false).unwrap();
    assert_eq!(released.outputs, rewired.outputs);

    assert!(
        doc.replace_input_wire(Some(a), Some(b), right, "point")
            .unwrap()
    );
    let restored = engine.evaluate_safe(&doc, &[], &|| false).unwrap();
    assert_eq!(restored.outputs, initial.outputs);
    let fresh = PortEvaluator::default()
        .evaluate_safe(&doc, &[], &|| false)
        .unwrap();
    assert_eq!(fresh.outputs, initial.outputs);
    assert_eq!(doc.project.graph.nodes.len(), 8);
    assert_eq!(doc.wires.len(), 8);
}
