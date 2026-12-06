use nodes::data_tree::PORT_PREFIX;
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluation, PortEvaluator, PortProject, PortRef, Wire,
};
use nodes::persistence::Project;
use std::collections::BTreeMap;

fn numbers(values: &[f64]) -> Tree {
    Tree {
        branches: BTreeMap::from([(
            vec![0],
            values.iter().copied().map(Value::Number).collect(),
        )]),
    }
}

fn read(result: &PortEvaluation, port: PortRef) -> Vec<f64> {
    let tree = result.outputs[&port].as_ref().unwrap();
    assert_eq!(tree.branches.len(), 1);
    tree.branches
        .values()
        .next()
        .unwrap()
        .iter()
        .map(|value| value.number().unwrap())
        .collect()
}

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn named(node: NodeId, port: u32) -> PortRef {
    PortRef { node, port }
}

fn wire(from: PortRef, to: NodeId, input: &str) -> Wire {
    Wire {
        from,
        to,
        input: input.into(),
    }
}

fn fixture(graph: &mut Graph) -> (NodeId, NodeId, NodeId) {
    let list = add(graph, NodeKind::Number);
    let pattern = add(graph, NodeKind::Number);
    let side = add(graph, NodeKind::Number);
    graph
        .node_mut(side)
        .unwrap()
        .params
        .insert("value".into(), 0.);
    graph
        .bake_node(list, &numbers(&[10., 20., 30., 40., 50.]))
        .unwrap();
    graph.bake_node(pattern, &numbers(&[1., 0.])).unwrap();
    (list, pattern, side)
}

#[test]
fn dispatch_transforms_survive_saved_chains_and_legacy_side_errors() {
    let mut graph = Graph::default();
    let (list, pattern, side) = fixture(&mut graph);
    let first = add(&mut graph, NodeKind::SetDispatch);
    let second = add(&mut graph, NodeKind::SetDispatch);
    let sink = add(&mut graph, NodeKind::Reroute);
    graph
        .node_mut(first)
        .unwrap()
        .params
        .insert(format!("{PORT_PREFIX}list"), 4.);
    // Legal Number output, but not a legal legacy Dispatch side.
    graph
        .node_mut(side)
        .unwrap()
        .params
        .insert("value".into(), 2.);
    let a = named(first, DISPATCH_A_PORT);
    let b = named(first, DISPATCH_B_PORT);
    let a2 = named(second, DISPATCH_A_PORT);
    let b2 = named(second, DISPATCH_B_PORT);
    let consumer = PortRef::primary(sink);
    let primary = PortRef::primary(first);
    let mut doc = PortProject::from_legacy(Project::new("dispatch chain", graph)).unwrap();
    for (source, target, input) in [
        (PortRef::primary(list), first, "list"),
        (PortRef::primary(pattern), first, "pattern"),
        (PortRef::primary(side), first, "side"),
        (a, second, "list"),
        (PortRef::primary(pattern), second, "pattern"),
        (b, sink, "value"),
    ] {
        doc.connect(source, target, input).unwrap();
    }
    let bytes = doc.encode().unwrap();
    let mut doc = PortProject::decode(&bytes).unwrap();
    assert_eq!(doc.encode().unwrap(), bytes);
    let mut evaluator = PortEvaluator::default();

    // Duplicate and differently ordered requests must not duplicate adapters.
    let initial = evaluator
        .evaluate_safe(&doc, &[b, a2, a2], &|| false)
        .unwrap();
    assert!(initial.outputs[&primary].is_err());
    assert_eq!(read(&initial, a), vec![50., 30., 10.]);
    assert_eq!(read(&initial, b), vec![40., 20.]);
    assert_eq!(read(&initial, a2), vec![50., 10.]);
    assert_eq!(read(&initial, consumer), vec![40., 20.]);
    assert!(!initial.outputs.contains_key(&b2));
    assert_eq!(initial.computed, 9);

    // The primary recovers, but both named sides and all their descendants
    // should keep their prior cache entries.
    doc.project
        .graph
        .node_mut(side)
        .unwrap()
        .params
        .insert("value".into(), 0.);
    let recovered = evaluator
        .evaluate_safe(&doc, &[a2, b], &|| false)
        .unwrap();
    assert_eq!(read(&recovered, primary), vec![50., 30., 10.]);
    assert_eq!(recovered.computed, 2);
    for port in [a, b, a2, consumer, PortRef::primary(second)] {
        assert!(recovered.timings[&port].cached);
    }

    // Changing the authored pattern modifier changes both named results and
    // the downstream chain; the legacy primary uses the identical settings.
    doc.project
        .graph
        .node_mut(first)
        .unwrap()
        .params
        .insert(format!("{PORT_PREFIX}pattern"), 4.);
    let edited_bytes = doc.encode().unwrap();
    let doc = PortProject::decode(&edited_bytes).unwrap();
    let changed = evaluator
        .evaluate_safe(&doc, &[a2, b], &|| false)
        .unwrap();
    assert_eq!(read(&changed, primary), vec![40., 20.]);
    assert_eq!(read(&changed, a), vec![40., 20.]);
    assert_eq!(read(&changed, b), vec![50., 30., 10.]);
    assert_eq!(read(&changed, a2), vec![40.]);
    assert_eq!(read(&changed, consumer), vec![50., 30., 10.]);
    for port in [a, b, a2, consumer] {
        assert!(!changed.timings[&port].cached);
    }
    let expanded = evaluator
        .evaluate_safe(&doc, &[b2, a2, b], &|| false)
        .unwrap();
    assert_eq!(read(&expanded, b2), vec![20.]);
    assert_eq!(expanded.computed, 1);
    for port in [a, b, a2, consumer] {
        assert!(expanded.timings[&port].cached);
    }
}

#[test]
fn many_dispatch_fanouts_share_one_adapter_per_named_endpoint() {
    const COUNT: usize = 128;
    let mut graph = Graph::default();
    let (list, pattern, side) = fixture(&mut graph);
    let mut wires = Vec::new();
    let mut endpoints = Vec::new();
    let mut consumers = Vec::new();
    for _ in 0..COUNT {
        let dispatch = add(&mut graph, NodeKind::SetDispatch);
        wires.extend([
            wire(PortRef::primary(list), dispatch, "list"),
            wire(PortRef::primary(pattern), dispatch, "pattern"),
            wire(PortRef::primary(side), dispatch, "side"),
        ]);
        for port in [DISPATCH_A_PORT, DISPATCH_B_PORT] {
            let source = named(dispatch, port);
            endpoints.push(source);
            for _ in 0..2 {
                let sink = add(&mut graph, NodeKind::Reroute);
                wires.push(wire(source, sink, "value"));
                consumers.push((source, PortRef::primary(sink)));
            }
        }
    }
    let mut doc = PortProject::from_legacy(Project::new("dispatch fanout", graph)).unwrap();
    doc.wires = wires;
    let mut doc = PortProject::decode(&doc.encode().unwrap()).unwrap();
    let mut evaluator = PortEvaluator::default();
    let warm = evaluator.evaluate_safe(&doc, &[], &|| false).unwrap();
    // 3 inputs, one primary, two named adapters and four consumers per node.
    assert_eq!(warm.computed, 3 + COUNT * 7);
    assert_eq!(warm.outputs.len(), warm.computed);
    doc.project
        .graph
        .node_mut(side)
        .unwrap()
        .params
        .insert("value".into(), 1.);
    let updated = evaluator
        .evaluate_safe(&doc, &endpoints, &|| false)
        .unwrap();
    assert_eq!(updated.computed, 1 + COUNT);
    assert_eq!(updated.cached, 2 + COUNT * 6);
    for (source, consumer) in consumers {
        let expected = if source.port == DISPATCH_A_PORT {
            vec![10., 30., 50.]
        } else {
            vec![20., 40.]
        };
        assert_eq!(read(&updated, source), expected);
        assert_eq!(read(&updated, consumer), expected);
        assert!(updated.timings[&source].cached);
        assert!(updated.timings[&consumer].cached);
    }
}
