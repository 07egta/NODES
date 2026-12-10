//! Multi-level routing: named Dispatch outputs feed Points whose own
//! named outputs feed another Point and ordinary arithmetic consumers.
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluation, PortEvaluator, PortProject, PortRef, X_PORT,
    Y_PORT, Z_PORT,
};
use nodes::persistence::Project;
use std::collections::BTreeMap;

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0.; 2]).unwrap()
}

fn param(graph: &mut Graph, id: NodeId, key: &str, value: f64) {
    graph.node_mut(id).unwrap().params.insert(key.into(), value);
}

fn endpoint(node: NodeId, port: u32) -> PortRef {
    PortRef { node, port }
}

fn number_list(values: &[f64]) -> Tree {
    Tree {
        branches: BTreeMap::from([(vec![0], values.iter().copied().map(Value::Number).collect())]),
    }
}

fn assert_value(result: &PortEvaluation, port: PortRef, value: Value) {
    assert!(!result.cancelled);
    assert_eq!(
        result.outputs[&port].as_ref().unwrap(),
        &Tree::single(value),
        "wrong tree at {port:?}"
    );
}

fn assert_number(result: &PortEvaluation, port: PortRef, expected: f64) {
    assert_value(result, port, Value::Number(expected));
}

fn assert_absent(result: &PortEvaluation, port: PortRef) {
    assert!(!result.outputs.contains_key(&port), "{port:?}");
    assert!(!result.timings.contains_key(&port), "{port:?}");
}

fn assert_chain(
    result: &PortEvaluation,
    points: [NodeId; 3],
    expected: [[f64; 3]; 3],
    sinks: [(NodeId, f64); 2],
) {
    for (node, xyz) in points.into_iter().zip(expected) {
        assert_value(result, PortRef::primary(node), Value::Point(xyz));
    }
    let [q, r, m] = points;
    let [qv, rv, mv] = expected;
    for (port, value) in [
        (endpoint(q, X_PORT), qv[0]),
        (endpoint(q, Y_PORT), qv[1]),
        (endpoint(r, X_PORT), rv[0]),
        (endpoint(m, X_PORT), mv[0]),
        (endpoint(m, Y_PORT), mv[1]),
        (endpoint(m, Z_PORT), mv[2]),
    ] {
        assert_number(result, port, value);
    }
    for (node, value) in sinks {
        assert_number(result, PortRef::primary(node), value);
    }
}

#[test]
fn nested_named_producers_reconverge_without_swapping_axes_or_leaking_old_values() {
    // In particular, create the consumers' wires first in the reverse case.
    // Intermediate producers must be evaluated after their own upstream ports.
    for reverse in [false, true] {
        let mut graph = Graph::default();
        let list = add(&mut graph, NodeKind::Number);
        let pattern = add(&mut graph, NodeKind::Number);
        let dispatch = add(&mut graph, NodeKind::SetDispatch);
        let p = add(&mut graph, NodeKind::Point);
        let q = add(&mut graph, NodeKind::Point);
        let r = add(&mut graph, NodeKind::Point);
        let m = add(&mut graph, NodeKind::Point);
        let delta = add(&mut graph, NodeKind::Subtract);
        let gap = add(&mut graph, NodeKind::Subtract);
        graph.bake_node(list, &number_list(&[8., 2.])).unwrap();
        graph.bake_node(pattern, &number_list(&[1., 0.])).unwrap();
        param(&mut graph, dispatch, "side", 1.);
        for (key, value) in [("x", 7.), ("y", -13.), ("z", 29.)] {
            param(&mut graph, p, key, value);
        }
        param(&mut graph, q, "x", 53.);
        let a = endpoint(dispatch, DISPATCH_A_PORT);
        let b = endpoint(dispatch, DISPATCH_B_PORT);
        let [px, py, pz] = [X_PORT, Y_PORT, Z_PORT].map(|port| endpoint(p, port));
        let [qx, qy, qz] = [X_PORT, Y_PORT, Z_PORT].map(|port| endpoint(q, port));
        let [rx, ry, rz] = [X_PORT, Y_PORT, Z_PORT].map(|port| endpoint(r, port));
        let [mx, my, mz] = [X_PORT, Y_PORT, Z_PORT].map(|port| endpoint(m, port));
        let mut doc = PortProject::from_legacy(Project::new("nested routing", graph)).unwrap();
        let mut routes = [
            (PortRef::primary(list), dispatch, "list"),
            (PortRef::primary(pattern), dispatch, "pattern"),
            (a, q, "x"),
            (px, q, "y"),
            (b, q, "z"),
            (b, r, "x"),
            (a, r, "y"),
            (px, r, "z"),
            (qx, m, "x"),
            (rx, m, "y"),
            (qy, m, "z"),
            (mx, delta, "a"),
            (my, delta, "b"),
            (my, gap, "a"),
            (mz, gap, "b"),
        ];
        if reverse {
            routes.reverse();
        }
        for (source, target, input) in routes {
            doc.connect(source, target, input).unwrap();
        }
        let points = [q, r, m];
        let initial = [[8., 7., 2.], [2., 8., 7.], [8., 2., 7.]];
        let mut eval = PortEvaluator::default();
        let cold = eval.evaluate_safe(&doc, &[], &|| false).unwrap();
        assert_chain(&cold, points, initial, [(delta, 6.), (gap, -5.)]);
        assert_number(&cold, a, 8.);
        assert_number(&cold, b, 2.);
        assert_number(&cold, PortRef::primary(dispatch), 2.);
        for port in [py, pz, qz, ry, rz] {
            assert_absent(&cold, port);
        }

        // The primary Points contain all three coordinates, but their
        // unconnected named adapters only exist during explicit requests.
        let original = doc.encode().unwrap();
        let visible = eval
            .evaluate_safe(&doc, &[qz, ry, pz, qz], &|| false)
            .unwrap();
        for (port, value) in [(qz, 2.), (ry, 8.), (pz, 29.)] {
            assert_number(&visible, port, value);
        }
        assert_chain(&visible, points, initial, [(delta, 6.), (gap, -5.)]);
        let hidden = eval.evaluate_safe(&doc, &[], &|| false).unwrap();
        for port in [py, pz, qz, ry, rz] {
            assert_absent(&hidden, port);
        }
        assert_eq!(doc.encode().unwrap(), original);

        // Replace one input of the intermediate multi-output producer.
        // The other Dispatch consumer and the other branch stay unchanged.
        assert!(doc.replace_input_wire(Some(a), Some(py), q, "x").unwrap());
        let edited = eval.evaluate_safe(&doc, &[], &|| false).unwrap();
        assert_chain(
            &edited,
            points,
            [[-13., 7., 2.], [2., 8., 7.], [-13., 2., 7.]],
            [(delta, -15.), (gap, -5.)],
        );
        assert_number(&edited, py, -13.);
        assert_number(&edited, a, 8.);
        assert!(doc.replace_input_wire(Some(py), None, q, "x").unwrap());
        let disconnected = eval.evaluate_safe(&doc, &[], &|| false).unwrap();
        assert_chain(
            &disconnected,
            points,
            [[53., 7., 2.], [2., 8., 7.], [53., 2., 7.]],
            [(delta, 51.), (gap, -5.)],
        );
        assert_absent(&disconnected, py);
        assert_number(&disconnected, a, 8.);

        // Edit a shared upstream coordinate after rewiring. Its fan-out must
        // reach both intermediate Points and the appropriate final sink.
        param(&mut doc.project.graph, p, "x", 11.);
        let expected = [[53., 11., 2.], [2., 8., 11.], [53., 2., 11.]];
        let warm = eval.evaluate_safe(&doc, &[], &|| false).unwrap();
        assert_chain(&warm, points, expected, [(delta, 51.), (gap, -9.)]);
        assert_number(&warm, px, 11.);
        let reopened = PortProject::decode(&doc.encode().unwrap()).unwrap();
        let fresh = PortEvaluator::default()
            .evaluate_safe(&reopened, &[], &|| false)
            .unwrap();
        assert_chain(&fresh, points, expected, [(delta, 51.), (gap, -9.)]);
        assert_eq!(warm.outputs, fresh.outputs);
        for port in [py, pz, qz, ry, rz] {
            assert_absent(&fresh, port);
        }
    }
}
