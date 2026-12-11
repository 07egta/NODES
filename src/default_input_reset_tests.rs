//! Regression fixtures for metadata-driven Inspector input reset.
//! This is independent of Parameter Internalise Data and node evaluation.
use super::{document_changed, reset_unconnected_input, same_calculation};
use nodes::model::{Graph, NodeKind};
use nodes::persistence::{History, Project, decode_project, encode_normal_copy};

#[test]
fn numeric_reset_restores_declared_default_and_preserves_siblings() {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Add, [0., 0.]).unwrap();
    let inputs = NodeKind::Add.spec().inputs;
    assert!(inputs.len() >= 2);
    let (first, second) = (inputs[0].key, inputs[1].key);
    let default = inputs[0].default.unwrap();
    graph
        .node_mut(id)
        .unwrap()
        .params
        .insert(first.into(), default + 10.);
    graph
        .node_mut(id)
        .unwrap()
        .params
        .insert(second.into(), 17.);
    assert!(reset_unconnected_input(graph.node_mut(id).unwrap(), first));
    let node = graph.node(id).unwrap();
    assert_eq!(node.params.get(first), None);
    assert_eq!(node.params.get(second), Some(&17.));
    assert_eq!(node.kind.spec().inputs[0].default, Some(default));
    assert!(!reset_unconnected_input(graph.node_mut(id).unwrap(), first));
    let reopened =
        decode_project(&encode_normal_copy(&Project::new("reset", graph)).unwrap()).unwrap();
    assert!(!reopened.graph.node(id).unwrap().params.contains_key(first));
    assert_eq!(
        reopened.graph.node(id).unwrap().params.get(second),
        Some(&17.)
    );
}

#[test]
fn no_default_or_unknown_input_does_not_mutate_project() {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Output, [0., 0.]).unwrap();
    let missing = NodeKind::Output
        .spec()
        .inputs
        .iter()
        .find(|s| s.default.is_none())
        .expect("Output exposes at least one required input");
    let key = missing.key;
    graph.node_mut(id).unwrap().params.insert(key.into(), 99.);
    let before = graph.clone();
    assert!(!reset_unconnected_input(graph.node_mut(id).unwrap(), key));
    assert!(!reset_unconnected_input(
        graph.node_mut(id).unwrap(),
        "not_a_port"
    ));
    assert_eq!(graph, before);
}

#[test]
fn connected_input_reset_keeps_wire_and_override_and_other_ports() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let target = graph.add(NodeKind::Add, [200., 0.]).unwrap();
    let [a, b] = [
        NodeKind::Add.spec().inputs[0].key,
        NodeKind::Add.spec().inputs[1].key,
    ];
    graph
        .node_mut(target)
        .unwrap()
        .params
        .insert(a.into(), 314.);
    graph
        .node_mut(target)
        .unwrap()
        .params
        .insert(b.into(), 271.);
    graph.connect(source, target, a).unwrap();
    let before = graph.clone();
    assert!(!reset_unconnected_input(graph.node_mut(target).unwrap(), a));
    assert_eq!(graph, before);
    assert!(reset_unconnected_input(graph.node_mut(target).unwrap(), b));
    let node = graph.node(target).unwrap();
    assert_eq!(node.inputs.get(a), Some(&source));
    assert_eq!(node.params.get(a), Some(&314.));
    assert!(!node.params.contains_key(b));
}

#[test]
fn reset_is_undoable_and_redoable_without_rewriting_wires() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let target = graph.add(NodeKind::Add, [200., 0.]).unwrap();
    graph.connect(source, target, "a").unwrap();
    graph
        .node_mut(target)
        .unwrap()
        .params
        .insert("b".into(), -0.0);
    let mut project = Project::new("reset undo", graph);
    let previous = project.clone();
    let mut history = History::default();
    history.checkpoint(&project);
    assert!(reset_unconnected_input(
        project.graph.node_mut(target).unwrap(),
        "b"
    ));
    assert!(document_changed(&previous, &project));
    assert!(!same_calculation(&previous.graph, &project.graph));
    let reset = project.clone();
    assert!(history.undo(&mut project));
    assert_eq!(
        project.graph.node(target).unwrap().params["b"].to_bits(),
        (-0.0_f64).to_bits()
    );
    assert_eq!(
        project.graph.node(target).unwrap().inputs.get("a"),
        Some(&source)
    );
    assert_eq!(project, previous);
    assert!(history.redo(&mut project));
    assert_eq!(project, reset);
}

#[test]
fn cancelled_reset_leaves_original_state_and_no_history() {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Sphere, [0., 0.]).unwrap();
    let spec = &NodeKind::Sphere.spec().inputs[0];
    graph
        .node_mut(id)
        .unwrap()
        .params
        .insert(spec.key.into(), 12.);
    let mut project = Project::new("cancel", graph);
    let before = project.clone();
    // Cancellation before invoking reset is a no-op. Undo of a completed
    // reset is the supported way to reverse it; there is no reset modal.
    let mut history = History::default();
    assert_eq!(project, before);
    assert!(!history.can_undo());
    assert!(!history.can_redo());
    // Once explicitly confirmed, existing History can restore the exact original.
    history.checkpoint(&project);
    assert!(reset_unconnected_input(
        project.graph.node_mut(id).unwrap(),
        spec.key
    ));
    assert!(history.undo(&mut project));
    assert_eq!(project, before);
}
