//! Mixed geometry/coordinate routing through the existing tagged graph.
//! The earlier #1594/#1595 fixtures own ordered scalar slots and disconnects.
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::{
    PortEvaluation, PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT, Z_PORT,
};
use nodes::persistence::Project;

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn set(graph: &mut Graph, id: NodeId, key: &str, value: f64) {
    graph.node_mut(id).unwrap().params.insert(key.into(), value);
}

fn endpoint(node: NodeId, port: u32) -> PortRef {
    PortRef { node, port }
}

fn assert_value(result: &PortEvaluation, port: PortRef, value: Value) {
    assert_eq!(
        result.outputs[&port].as_ref().unwrap(),
        &Tree::single(value),
        "wrong endpoint value: {port:?}"
    );
}

#[test]
fn geometry_primary_and_coordinates_feed_a_second_point_without_cross_talk() {
    let mut graph = Graph::default();
    let p = add(&mut graph, NodeKind::Point);
    let q = add(&mut graph, NodeKind::Point);
    let original_geometry = add(&mut graph, NodeKind::Reroute);
    let derived_geometry = add(&mut graph, NodeKind::Reroute);
    let original_component = add(&mut graph, NodeKind::PointComponent);
    let derived_component = add(&mut graph, NodeKind::PointComponent);
    let numeric_fanout = add(&mut graph, NodeKind::Reroute);
    let derived_numeric = add(&mut graph, NodeKind::Reroute);

    for (key, value) in ["x", "y", "z"].into_iter().zip([3., 4., 12.]) {
        set(&mut graph, p, key, value);
    }
    set(&mut graph, q, "y", 9.);
    set(&mut graph, original_component, "axis", 2.);
    set(&mut graph, derived_component, "axis", 1.);

    let px = endpoint(p, X_PORT);
    let pz = endpoint(p, Z_PORT);
    let qy = endpoint(q, Y_PORT);
    let mut doc = PortProject::from_legacy(Project::new("geometry and axes", graph)).unwrap();
    // Named coordinates reconstruct another point, while both primary Point
    // trees remain live on separate geometry and typed PointComponent paths.
    for (from, to, input) in [
        (PortRef::primary(q), derived_geometry, "value"),
        (pz, q, "z"),
        (PortRef::primary(p), original_component, "point"),
        (px, numeric_fanout, "value"),
        (qy, derived_numeric, "value"),
        (PortRef::primary(p), original_geometry, "value"),
        (px, q, "x"),
        (PortRef::primary(q), derived_component, "point"),
    ] {
        doc.connect(from, to, input).unwrap();
    }

    let wires = doc.wires.clone();
    let mut evaluator = PortEvaluator::default();
    for (input, expected_derived) in [
        ([3., 4., 12.], [3., 9., 12.]),
        ([-5., -8., 17.], [-5., 9., 17.]),
    ] {
        for (key, value) in ["x", "y", "z"].into_iter().zip(input) {
            set(&mut doc.project.graph, p, key, value);
        }
        let result = evaluator.evaluate_safe(&doc, &[], &|| false).unwrap();
        assert!(!result.cancelled);
        let cold = PortEvaluator::default()
            .evaluate_safe(&doc, &[], &|| false)
            .unwrap();
        assert_eq!(result.outputs, cold.outputs);

        for (node, expected) in [
            (p, input),
            (original_geometry, input),
            (q, expected_derived),
            (derived_geometry, expected_derived),
        ] {
            assert_value(&result, PortRef::primary(node), Value::Point(expected));
        }
        for (port, expected) in [
            (px, input[0]),
            (pz, input[2]),
            (qy, 9.),
            (PortRef::primary(numeric_fanout), input[0]),
            (PortRef::primary(derived_numeric), 9.),
            (PortRef::primary(original_component), input[2]),
            (PortRef::primary(derived_component), 9.),
        ] {
            assert_value(&result, port, Value::Number(expected));
        }
        // The primary point's full geometry is available even though its Y
        // projection was never requested, and q has only a Y projection.
        for unused in [
            endpoint(p, Y_PORT),
            endpoint(q, X_PORT),
            endpoint(q, Z_PORT),
        ] {
            assert!(!result.outputs.contains_key(&unused));
            assert!(!result.timings.contains_key(&unused));
        }
        assert_eq!(doc.wires, wires);
        assert_eq!(doc.project.graph.nodes.len(), 8);
    }
}
