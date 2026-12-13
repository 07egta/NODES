//! Geometry-valued routing through the existing tagged PortProject.
//! No native PortGraph, grouped evaluator, or ordinary canvas migration.
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluation, PortEvaluator, PortProject, PortRef, X_PORT,
    Y_PORT, Z_PORT,
};
use nodes::persistence::Project;

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0.; 2]).unwrap()
}

fn parameter(graph: &mut Graph, node: NodeId, key: &str, value: f64) {
    graph
        .node_mut(node)
        .unwrap()
        .params
        .insert(key.into(), value);
}

fn component(graph: &mut Graph, axis: f64) -> NodeId {
    let node = add(graph, NodeKind::PointComponent);
    parameter(graph, node, "axis", axis);
    node
}

fn endpoint(node: NodeId, port: u32) -> PortRef {
    PortRef { node, port }
}

fn tree(items: Vec<Value>) -> Tree {
    Tree {
        branches: [(vec![0], items)].into(),
    }
}

fn points(items: &[[f64; 3]]) -> Tree {
    tree(items.iter().copied().map(Value::Point).collect())
}

fn numbers(items: &[f64]) -> Tree {
    tree(items.iter().copied().map(Value::Number).collect())
}

fn expect(result: &PortEvaluation, port: PortRef, expected: Tree) {
    assert!(!result.cancelled);
    assert_eq!(
        result.outputs[&port].as_ref().unwrap(),
        &expected,
        "wrong typed tree at {port:?}"
    );
    assert!(result.timings.contains_key(&port));
}

fn absent(result: &PortEvaluation, port: PortRef) {
    assert!(!result.outputs.contains_key(&port), "{port:?}");
    assert!(!result.timings.contains_key(&port), "{port:?}");
}

#[test]
fn geometry_dispatch_lanes_recompose_points_and_feed_typed_secondary_outputs() {
    let mut graph = Graph::default();
    let source = add(&mut graph, NodeKind::Reroute);
    let mask = add(&mut graph, NodeKind::Number);
    let dispatch = add(&mut graph, NodeKind::SetDispatch);
    let x = component(&mut graph, 0.);
    let y = component(&mut graph, 1.);
    let z = component(&mut graph, 2.);
    let relay = add(&mut graph, NodeKind::Reroute);
    let combined = add(&mut graph, NodeKind::Point);
    let geometry_sink = add(&mut graph, NodeKind::Reroute);
    let x_sink = add(&mut graph, NodeKind::Reroute);
    let y_sink = add(&mut graph, NodeKind::Reroute);

    let a_points = [[2., 3., 5.], [19., 23., 29.]];
    let b_points = [[11., 13., 17.], [31., 37., 41.]];
    graph
        .bake_node(
            source,
            &points(&[a_points[0], b_points[0], a_points[1], b_points[1]]),
        )
        .unwrap();
    graph.bake_node(mask, &numbers(&[1., 0.])).unwrap();
    // The legacy primary is deliberately B, not the named A.
    parameter(&mut graph, dispatch, "side", 1.);

    let a = endpoint(dispatch, DISPATCH_A_PORT);
    let b = endpoint(dispatch, DISPATCH_B_PORT);
    let [cx, cy, cz] = [X_PORT, Y_PORT, Z_PORT].map(|port| endpoint(combined, port));
    assert_eq!(a.port, cx.port);
    assert_eq!(b.port, cy.port);
    let mut doc = PortProject::from_legacy(Project::new("typed geometry routing", graph)).unwrap();
    for (from, to, input) in [
        (PortRef::primary(source), dispatch, "list"),
        (PortRef::primary(mask), dispatch, "pattern"),
        (a, x, "point"),
        (b, y, "point"),
        (a, z, "point"),
        (b, relay, "value"),
        (PortRef::primary(x), combined, "x"),
        (PortRef::primary(y), combined, "y"),
        (PortRef::primary(z), combined, "z"),
        (PortRef::primary(combined), geometry_sink, "value"),
        (cx, x_sink, "value"),
        (cy, y_sink, "value"),
    ] {
        doc.connect(from, to, input).unwrap();
    }

    let check_combined = |result: &PortEvaluation, ys: [f64; 2], rebuilt: [[f64; 3]; 2]| {
        expect(result, a, points(&a_points));
        expect(result, PortRef::primary(dispatch), points(&b_points));
        expect(result, PortRef::primary(x), numbers(&[2., 19.]));
        expect(result, PortRef::primary(y), numbers(&ys));
        expect(result, PortRef::primary(z), numbers(&[5., 29.]));
        expect(result, PortRef::primary(combined), points(&rebuilt));
        expect(result, PortRef::primary(geometry_sink), points(&rebuilt));
        expect(result, cx, numbers(&[2., 19.]));
        expect(result, cy, numbers(&ys));
        expect(result, PortRef::primary(x_sink), numbers(&[2., 19.]));
        expect(result, PortRef::primary(y_sink), numbers(&ys));
    };

    let mut evaluator = PortEvaluator::default();
    let initial = evaluator.evaluate_safe(&doc, &[], &|| false).unwrap();
    check_combined(&initial, [13., 37.], [[2., 13., 5.], [19., 37., 29.]]);
    expect(&initial, b, points(&b_points));
    expect(&initial, PortRef::primary(relay), points(&b_points));
    absent(&initial, cz);

    // Change only the geometry source of Y. B still has a geometry consumer.
    assert!(
        doc.replace_input_wire(Some(b), Some(a), y, "point")
            .unwrap()
    );
    let rewired = evaluator.evaluate_safe(&doc, &[], &|| false).unwrap();
    check_combined(&rewired, [3., 23.], a_points);
    expect(&rewired, b, points(&b_points));
    expect(&rewired, PortRef::primary(relay), points(&b_points));
    absent(&rewired, cz);

    // Removing the last B wire must not substitute the equally valued
    // primary or another producer's numeric port 2 for the missing endpoint.
    assert!(
        doc.replace_input_wire(Some(b), Some(a), relay, "value")
            .unwrap()
    );
    let released = evaluator.evaluate_safe(&doc, &[], &|| false).unwrap();
    check_combined(&released, [3., 23.], a_points);
    expect(&released, PortRef::primary(relay), points(&a_points));
    absent(&released, b);
    absent(&released, cz);

    let wires = doc.wires.clone();
    let demanded = evaluator
        .evaluate_safe(&doc, &[cz, b, b], &|| false)
        .unwrap();
    check_combined(&demanded, [3., 23.], a_points);
    expect(&demanded, PortRef::primary(relay), points(&a_points));
    expect(&demanded, b, points(&b_points));
    expect(&demanded, cz, numbers(&[5., 29.]));
    assert_eq!(doc.wires, wires);

    // Reusing the evaluator must not leave a stale B or Z observation.
    let hidden = evaluator.evaluate_safe(&doc, &[], &|| false).unwrap();
    let fresh = PortEvaluator::default()
        .evaluate_safe(&doc, &[], &|| false)
        .unwrap();
    for result in [&hidden, &fresh] {
        check_combined(result, [3., 23.], a_points);
        expect(result, PortRef::primary(relay), points(&a_points));
        absent(result, b);
        absent(result, cz);
    }
}
