//! Public-state regression fixtures for disabling and re-enabling a component.
use nodes::diagnostics::diagnose;
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn set(graph: &mut Graph, id: NodeId, key: &str, value: f64) {
    graph.node_mut(id).unwrap().params.insert(key.into(), value);
}

fn expect_number(result: &Evaluation, id: NodeId, expected: f64) {
    let expected = Tree::single(Value::Number(expected));
    assert_eq!(result.outputs[&id], Ok(expected));
}

fn expect_no_data(result: &Evaluation, id: NodeId) {
    assert_eq!(result.outputs[&id].as_ref().unwrap().item_count(), 0);
}

fn evaluate(evaluator: &mut Evaluator, graph: &Graph) -> Evaluation {
    let warm = evaluator.evaluate(graph, &|| false);
    assert!(!warm.cancelled);
    let fresh = Evaluator::default().evaluate(graph, &|| false);
    assert!(!fresh.cancelled);
    assert_eq!(warm.outputs, fresh.outputs);
    warm
}

#[test]
fn disable_fanout_clears_previous_values_and_reenable_uses_latest_inputs() {
    let mut graph = Graph::default();
    let source = add(&mut graph, NodeKind::Number);
    let middle = add(&mut graph, NodeKind::Add);
    let relay = add(&mut graph, NodeKind::Reroute);
    let downstream = add(&mut graph, NodeKind::Multiply);
    let independent = add(&mut graph, NodeKind::Add);
    set(&mut graph, source, "value", 3.);
    set(&mut graph, middle, "b", 4.);
    set(&mut graph, downstream, "b", 2.);
    set(&mut graph, independent, "b", 100.);
    graph.connect(source, middle, "a").unwrap();
    graph.connect(middle, relay, "value").unwrap();
    graph.connect(middle, downstream, "a").unwrap();
    graph.connect(source, independent, "a").unwrap();
    let original_wires = graph.clone();

    let mut evaluator = Evaluator::default();
    let before = evaluate(&mut evaluator, &graph);
    expect_number(&before, middle, 7.);
    expect_number(&before, relay, 7.);
    expect_number(&before, downstream, 14.);
    expect_number(&before, independent, 103.);

    graph.node_mut(middle).unwrap().off = true;
    let disabled = evaluate(&mut evaluator, &graph);
    assert_eq!(disabled.outputs[&middle], Ok(Tree::default()));
    assert_eq!(disabled.outputs[&relay], Ok(Tree::default()));
    expect_no_data(&disabled, downstream);
    expect_number(&disabled, independent, 103.);
    assert!(!disabled.node_timings[&middle].cached);

    // Edit both sides of the disabled component without reconnecting anything.
    set(&mut graph, source, "value", 11.);
    set(&mut graph, middle, "b", 6.);
    let edited = evaluate(&mut evaluator, &graph);
    assert_eq!(edited.outputs[&middle], Ok(Tree::default()));
    assert_eq!(edited.outputs[&relay], Ok(Tree::default()));
    expect_no_data(&edited, downstream);
    expect_number(&edited, independent, 111.);
    assert!(!edited.node_timings[&middle].cached);

    graph.node_mut(middle).unwrap().off = false;
    let recovered = evaluate(&mut evaluator, &graph);
    expect_number(&recovered, middle, 17.);
    expect_number(&recovered, relay, 17.);
    expect_number(&recovered, downstream, 34.);
    expect_number(&recovered, independent, 111.);
    for node in &graph.nodes {
        let old = original_wires.node(node.id).unwrap();
        assert_eq!(node.inputs, old.inputs);
        assert_eq!(node.preview, old.preview);
    }
}

#[test]
fn disabled_error_is_not_a_current_failure_and_reenable_reports_unfixed_error() {
    let mut graph = Graph::default();
    let divide = add(&mut graph, NodeKind::Divide);
    let consumer = add(&mut graph, NodeKind::Add);
    set(&mut graph, divide, "a", 12.);
    set(&mut graph, divide, "b", 0.);
    set(&mut graph, consumer, "b", 5.);
    graph.connect(divide, consumer, "a").unwrap();
    let mut evaluator = Evaluator::default();

    let failed = evaluate(&mut evaluator, &graph);
    assert!(failed.outputs[&divide].is_err());
    assert!(failed.outputs[&consumer].is_err());
    let report = diagnose(&graph, &failed);
    assert_eq!(report.summary.failed_count, 2);
    assert_eq!(report.summary.root_failure_count, 1);
    assert_eq!(report.summary.blocked_count, 1);

    graph.node_mut(divide).unwrap().off = true;
    let disabled = evaluate(&mut evaluator, &graph);
    assert_eq!(disabled.outputs[&divide], Ok(Tree::default()));
    expect_no_data(&disabled, consumer);
    let report = diagnose(&graph, &disabled);
    assert_eq!(report.summary.disabled_count, 1);
    assert_eq!(report.disabled_nodes[0].id, divide);
    assert_eq!(report.summary.successful_count, 1);
    assert_eq!(report.summary.failed_count, 0);
    assert!(report.root_failures.is_empty());
    assert!(report.blocked_nodes.is_empty());

    graph.node_mut(divide).unwrap().off = false;
    let still_failed = evaluate(&mut evaluator, &graph);
    assert!(still_failed.outputs[&divide].is_err());
    assert!(still_failed.outputs[&consumer].is_err());

    set(&mut graph, divide, "b", 4.);
    let repaired = evaluate(&mut evaluator, &graph);
    expect_number(&repaired, divide, 3.);
    expect_number(&repaired, consumer, 8.);
    let report = diagnose(&graph, &repaired);
    assert_eq!(report.summary.disabled_count, 0);
    assert_eq!(report.summary.failed_count, 0);
    assert_eq!(report.summary.successful_count, 2);
}

#[test]
fn preview_flag_does_not_disable_dataflow_and_off_does_not_change_preview_flag() {
    let mut graph = Graph::default();
    let source = add(&mut graph, NodeKind::Number);
    let consumer = add(&mut graph, NodeKind::Add);
    set(&mut graph, source, "value", 8.);
    set(&mut graph, consumer, "b", 2.);
    graph.connect(source, consumer, "a").unwrap();
    graph.node_mut(source).unwrap().preview = true;
    let mut evaluator = Evaluator::default();
    let visible = evaluate(&mut evaluator, &graph);
    expect_number(&visible, consumer, 10.);

    graph.node_mut(source).unwrap().preview = false;
    let hidden = evaluate(&mut evaluator, &graph);
    assert_eq!(hidden.outputs, visible.outputs);

    graph.node_mut(source).unwrap().off = true;
    let disabled = evaluate(&mut evaluator, &graph);
    assert_eq!(disabled.outputs[&source], Ok(Tree::default()));
    expect_no_data(&disabled, consumer);

    graph.node_mut(source).unwrap().off = false;
    let enabled = evaluate(&mut evaluator, &graph);
    assert!(!graph.node(source).unwrap().preview);
    assert_eq!(enabled.outputs, visible.outputs);
}
