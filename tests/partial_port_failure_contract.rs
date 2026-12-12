//! Regression witnesses for the current experimental PortEvaluator contract.
//! A missing map entry is not an empty successful tree or a port error.
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluation, PortEvaluator, PortProject, PortRef,
};
use nodes::persistence::Project;
use std::collections::BTreeMap;

fn number(graph: &mut Graph, value: f64) -> NodeId {
    let id = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph
        .node_mut(id)
        .unwrap()
        .params
        .insert("value".into(), value);
    id
}

fn values(items: &[f64]) -> Tree {
    Tree {
        branches: BTreeMap::from([(vec![0], items.iter().copied().map(Value::Number).collect())]),
    }
}

fn successful(result: &PortEvaluation, port: PortRef, expected: &Tree) {
    assert_eq!(
        result.outputs.get(&port).unwrap().as_ref().unwrap(),
        expected
    );
    assert!(result.timings.contains_key(&port));
}

fn failed(result: &PortEvaluation, port: PortRef, diagnostic: &str) {
    let error = result.outputs.get(&port).unwrap().as_ref().unwrap_err();
    assert!(error.contains(diagnostic), "{port:?}: {error}");
    assert!(result.timings.contains_key(&port));
}

#[test]
fn partial_failure_distinguishes_zero_empty_branch_absent_and_error() {
    let mut graph = Graph::default();
    let list = number(&mut graph, 0.);
    graph.bake_node(list, &values(&[0., 12.])).unwrap();
    let pattern = number(&mut graph, 1.);
    // Valid Number, but outside the legacy Dispatch side input's 0..=1 range.
    let selector = number(&mut graph, 2.);
    let dispatch = graph.add(NodeKind::SetDispatch, [0., 0.]).unwrap();
    let primary_sink = graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    let a_sink = graph.add(NodeKind::Reroute, [0., 0.]).unwrap();

    let primary = PortRef::primary(dispatch);
    let a = PortRef {
        node: dispatch,
        port: DISPATCH_A_PORT,
    };
    let b = PortRef {
        node: dispatch,
        port: DISPATCH_B_PORT,
    };
    let primary_sink = PortRef::primary(primary_sink);
    let a_sink = PortRef::primary(a_sink);
    let mut project = PortProject::from_legacy(Project::new("partial failure", graph)).unwrap();
    for (source, input) in [(list, "list"), (pattern, "pattern"), (selector, "side")] {
        project
            .connect(PortRef::primary(source), dispatch, input)
            .unwrap();
    }
    project
        .connect(primary, primary_sink.node, "value")
        .unwrap();
    project.connect(a, a_sink.node, "value").unwrap();

    let mut evaluator = PortEvaluator::default();
    let initial = evaluator.evaluate_safe(&project, &[a], &|| false).unwrap();
    assert!(!initial.cancelled);
    successful(&initial, a, &values(&[0., 12.]));
    successful(&initial, a_sink, &values(&[0., 12.]));
    failed(&initial, primary, "範囲");
    failed(&initial, primary_sink, "入力元にエラー");
    assert!(!initial.outputs.contains_key(&b));
    assert!(!initial.timings.contains_key(&b));

    // Demand B explicitly: all list entries go to A, so B is a successful
    // tree with an explicit empty root branch, not a missing or failed port.
    let expanded = evaluator
        .evaluate_safe(&project, &[b, a], &|| false)
        .unwrap();
    assert!(!expanded.cancelled);
    successful(&expanded, b, &values(&[]));
    successful(&expanded, a, &values(&[0., 12.]));
    failed(&expanded, primary, "範囲");
    failed(&expanded, primary_sink, "入力元にエラー");

    // Repair only the legacy selector. The failed producer and consumer must
    // recover to the empty tree, without substituting the healthy A payload.
    project
        .project
        .graph
        .node_mut(selector)
        .unwrap()
        .params
        .insert("value".into(), 1.);
    let repaired = evaluator
        .evaluate_safe(&project, &[a, b], &|| false)
        .unwrap();
    assert!(!repaired.cancelled);
    for port in [primary, primary_sink, b] {
        successful(&repaired, port, &values(&[]));
    }
    for port in [a, a_sink] {
        successful(&repaired, port, &values(&[0., 12.]));
    }

    // A previously materialized port is absent again when no wire or request
    // needs it. The evaluator must not expose an old cached payload.
    let narrowed = evaluator.evaluate_safe(&project, &[a], &|| false).unwrap();
    assert!(!narrowed.outputs.contains_key(&b));
    assert!(!narrowed.timings.contains_key(&b));
    successful(&narrowed, primary, &values(&[]));
}

#[test]
fn shared_required_input_failure_is_not_reported_as_empty_success() {
    let mut graph = Graph::default();
    let list = number(&mut graph, 8.);
    let pattern = number(&mut graph, 0.);
    let unrelated = PortRef::primary(number(&mut graph, 0.));
    let dispatch = graph.add(NodeKind::SetDispatch, [0., 0.]).unwrap();
    let sink = PortRef::primary(graph.add(NodeKind::Reroute, [0., 0.]).unwrap());
    let primary = PortRef::primary(dispatch);
    let a = PortRef {
        node: dispatch,
        port: DISPATCH_A_PORT,
    };
    let b = PortRef {
        node: dispatch,
        port: DISPATCH_B_PORT,
    };

    let mut project = PortProject::from_legacy(Project::new("missing pattern", graph)).unwrap();
    project
        .connect(PortRef::primary(list), dispatch, "list")
        .unwrap();
    project.connect(b, sink.node, "value").unwrap();
    let mut evaluator = PortEvaluator::default();

    // Missing required input is a node error, not an absent output map entry.
    let missing = evaluator
        .evaluate_safe(&project, &[a, b], &|| false)
        .unwrap();
    assert!(!missing.cancelled);
    for port in [primary, a, b] {
        failed(&missing, port, "接続してください");
    }
    failed(&missing, sink, "入力元にエラー");
    successful(&missing, unrelated, &values(&[0.]));

    project
        .connect(PortRef::primary(pattern), dispatch, "pattern")
        .unwrap();
    let repaired = evaluator
        .evaluate_safe(&project, &[b, a], &|| false)
        .unwrap();
    assert!(!repaired.cancelled);
    for port in [primary, a] {
        successful(&repaired, port, &values(&[]));
    }
    for port in [b, sink] {
        successful(&repaired, port, &values(&[8.]));
    }
    successful(&repaired, unrelated, &values(&[0.]));
}
