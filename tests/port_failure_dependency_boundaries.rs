//! Supplemental regression witnesses for dependency-scoped errors on the
//! experimental lowered port graph. See #1593 for empty Dispatch branches and
//! missing common inputs; this fixture exercises different dependency edges.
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

fn param(graph: &mut Graph, id: NodeId, key: &str, value: f64) {
    graph.node_mut(id).unwrap().params.insert(key.into(), value);
}

fn numbers(items: &[f64]) -> Tree {
    Tree {
        branches: BTreeMap::from([(vec![0], items.iter().copied().map(Value::Number).collect())]),
    }
}

fn success(result: &PortEvaluation, endpoint: PortRef, expected: Tree) {
    assert_eq!(
        result.outputs[&endpoint].as_ref().unwrap(),
        &expected,
        "{endpoint:?}"
    );
    assert!(result.timings.contains_key(&endpoint));
}

fn failure(result: &PortEvaluation, endpoint: PortRef, diagnostic: &str) {
    let error = result.outputs[&endpoint].as_ref().unwrap_err();
    assert!(error.contains(diagnostic), "{endpoint:?}: {error}");
    assert!(result.timings.contains_key(&endpoint));
}

fn absent(result: &PortEvaluation, endpoint: PortRef) {
    assert!(!result.outputs.contains_key(&endpoint));
    assert!(!result.timings.contains_key(&endpoint));
}

#[test]
fn upstream_selector_error_isolated_from_named_dispatch_and_reconvergence() {
    let mut graph = Graph::default();
    let list = add(&mut graph, NodeKind::Number);
    graph.bake_node(list, &numbers(&[11., 47.])).unwrap();
    let pattern = add(&mut graph, NodeKind::Number);
    graph.bake_node(pattern, &numbers(&[1., 0.])).unwrap();
    let selector = add(&mut graph, NodeKind::Divide);
    param(&mut graph, selector, "a", 1.);
    param(&mut graph, selector, "b", 1.);
    let dispatch = add(&mut graph, NodeKind::SetDispatch);
    let sink = add(&mut graph, NodeKind::Reroute);
    let join = add(&mut graph, NodeKind::Subtract);
    let primary = PortRef::primary(dispatch);
    let selector_port = PortRef::primary(selector);
    let sink_port = PortRef::primary(sink);
    let join_port = PortRef::primary(join);
    let [a, b] = [DISPATCH_A_PORT, DISPATCH_B_PORT].map(|port| PortRef {
        node: dispatch,
        port,
    });

    let mut doc = PortProject::from_legacy(Project::new("selector failure", graph)).unwrap();
    for (from, to, input) in [
        (PortRef::primary(list), dispatch, "list"),
        (PortRef::primary(pattern), dispatch, "pattern"),
        (selector_port, dispatch, "side"),
        (a, sink, "value"),
        (primary, join, "a"),
        (a, join, "b"),
    ] {
        doc.connect(from, to, input).unwrap();
    }
    let mut evaluator = PortEvaluator::default();

    // Start with a real cached result. The primary selects B, not A.
    let warm = evaluator.evaluate_safe(&doc, &[b], &|| false).unwrap();
    assert!(!warm.cancelled);
    success(&warm, primary, numbers(&[47.]));
    success(&warm, a, numbers(&[11.]));
    success(&warm, b, numbers(&[47.]));
    success(&warm, join_port, numbers(&[36.]));

    // Inject an actual upstream execution error, not an invalid side value.
    // Repeat after recovery to catch stale successful values in either path.
    for divisor in [0., 1., 0.] {
        param(&mut doc.project.graph, selector, "b", divisor);
        if divisor == 1. {
            param(&mut doc.project.graph, selector, "a", 0.);
        }
        let result = evaluator.evaluate_safe(&doc, &[b], &|| false).unwrap();
        assert!(!result.cancelled);
        success(&result, a, numbers(&[11.]));
        success(&result, b, numbers(&[47.]));
        success(&result, sink_port, numbers(&[11.]));
        if divisor == 0. {
            failure(&result, selector_port, "ゼロでは割れません");
            failure(&result, primary, "入力元にエラー");
            failure(&result, join_port, "入力元にエラー");
        } else {
            success(&result, selector_port, numbers(&[0.]));
            success(&result, primary, numbers(&[11.]));
            // A genuine numeric zero is not an empty output or error.
            success(&result, join_port, numbers(&[0.]));
        }
    }

    // B is neither connected nor requested now. Its prior successful
    // materialization must not leak into the current observation.
    let narrowed = evaluator.evaluate_safe(&doc, &[], &|| false).unwrap();
    assert!(!narrowed.cancelled);
    absent(&narrowed, b);
    success(&narrowed, a, numbers(&[11.]));
    failure(&narrowed, primary, "入力元にエラー");
    failure(&narrowed, join_port, "入力元にエラー");
}

#[test]
fn shared_point_failure_differs_from_disabled_empty_and_invalid_request() {
    let mut graph = Graph::default();
    let divide = add(&mut graph, NodeKind::Divide);
    param(&mut graph, divide, "a", 6.);
    param(&mut graph, divide, "b", 2.);
    let point = add(&mut graph, NodeKind::Point);
    param(&mut graph, point, "y", -7.);
    param(&mut graph, point, "z", 19.);
    let healthy = add(&mut graph, NodeKind::Point);
    param(&mut graph, healthy, "x", 0.);
    let sink = add(&mut graph, NodeKind::Reroute);
    let sink_port = PortRef::primary(sink);
    let primary = PortRef::primary(point);
    let [x, y, z] = [X_PORT, Y_PORT, Z_PORT].map(|port| PortRef { node: point, port });
    let healthy_x = PortRef {
        node: healthy,
        port: X_PORT,
    };

    let mut doc = PortProject::from_legacy(Project::new("point failure", graph)).unwrap();
    doc.connect(PortRef::primary(divide), point, "x").unwrap();
    doc.connect(y, sink, "value").unwrap();
    let mut evaluator = PortEvaluator::default();
    let requested = [x, healthy_x];

    let warm = evaluator
        .evaluate_safe(&doc, &requested, &|| false)
        .unwrap();
    assert!(!warm.cancelled);
    success(&warm, primary, Tree::single(Value::Point([3., -7., 19.])));
    success(&warm, x, numbers(&[3.]));
    success(&warm, y, numbers(&[-7.]));
    success(&warm, sink_port, numbers(&[-7.]));
    success(&warm, healthy_x, numbers(&[0.]));
    absent(&warm, z);

    param(&mut doc.project.graph, divide, "b", 0.);
    let failed = evaluator
        .evaluate_safe(&doc, &requested, &|| false)
        .unwrap();
    assert!(!failed.cancelled);
    for endpoint in [primary, x, y, sink_port] {
        failure(&failed, endpoint, "入力元にエラー");
    }
    success(&failed, healthy_x, numbers(&[0.]));
    absent(&failed, z);

    // XYZ depends on a single primary tuple. A disabled producer instead
    // publishes a successful branchless Tree, even with its upstream error.
    doc.project.graph.node_mut(point).unwrap().off = true;
    let empty = evaluator
        .evaluate_safe(&doc, &[x, z, healthy_x], &|| false)
        .unwrap();
    assert!(!empty.cancelled);
    failure(&empty, PortRef::primary(divide), "ゼロでは割れません");
    for endpoint in [primary, x, y, z, sink_port] {
        success(&empty, endpoint, Tree::default());
    }
    success(&empty, healthy_x, numbers(&[0.]));

    doc.project.graph.node_mut(point).unwrap().off = false;
    let invalid = PortRef {
        node: point,
        port: 999,
    };
    // An undeclared output rejects the entire call; it cannot be mistaken
    // for an absent entry inside a successful PortEvaluation.
    let error = evaluator
        .evaluate_safe(&doc, &[healthy_x, invalid], &|| false)
        .unwrap_err();
    assert!(error.contains("unknown source output port"), "{error}");

    let again = evaluator
        .evaluate_safe(&doc, &requested, &|| false)
        .unwrap();
    assert!(!again.cancelled);
    for endpoint in [primary, x, y, sink_port] {
        failure(&again, endpoint, "入力元にエラー");
    }
    absent(&again, z);
    success(&again, healthy_x, numbers(&[0.]));

    param(&mut doc.project.graph, divide, "b", 3.);
    let repaired = evaluator
        .evaluate_safe(&doc, &[x, z, healthy_x], &|| false)
        .unwrap();
    assert!(!repaired.cancelled);
    success(
        &repaired,
        primary,
        Tree::single(Value::Point([2., -7., 19.])),
    );
    for (endpoint, value) in [(x, 2.), (y, -7.), (z, 19.), (sink_port, -7.)] {
        success(&repaired, endpoint, numbers(&[value]));
    }
    success(&repaired, healthy_x, numbers(&[0.]));
}
