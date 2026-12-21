//! Reuse contracts for the existing Cluster evaluator and saved part format.
use nodes::cluster;
use nodes::cluster_reuse::{
    duplicate_instance, fork_revision, instantiate_bound, public_inputs, rename_public_input,
    retarget_instance, set_numeric_default,
};
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind as K, Tree, Value};
use nodes::persistence::{self, Project};
use std::collections::BTreeMap;

fn output(graph: &Graph, id: NodeId) -> Result<Tree, String> {
    Evaluator::default()
        .evaluate(graph, &|| false)
        .outputs
        .remove(&id)
        .ok_or_else(|| "計算結果がありません。".to_owned())?
}

fn definition_id(graph: &Graph, id: NodeId) -> u64 {
    graph.node(id).unwrap().cluster.unwrap()
}

fn number(graph: &mut Graph, value: f64) -> Result<NodeId, String> {
    let id = graph.add(K::Number, [0., 0.])?;
    graph
        .node_mut(id)
        .unwrap()
        .params
        .insert("value".into(), value);
    Ok(id)
}

#[test]
fn helix_pipe_reuse_matches_ungrouped_geometry_and_roundtrip() -> Result<(), String> {
    let mut graph = Graph::default();
    let radius = number(&mut graph, 20.)?;
    let helix = graph.add(K::Helix, [100., 0.])?;
    graph.node_mut(helix).unwrap().params.extend([
        ("height".into(), 40.),
        ("turns".into(), 2.),
        ("segments".into(), 64.),
    ]);
    graph.connect(radius, helix, "radius")?;
    let pipe = graph.add(K::Pipe, [200., 0.])?;
    graph
        .node_mut(pipe)
        .unwrap()
        .params
        .extend([("radius".into(), 2.), ("sides".into(), 8.)]);
    graph.connect(helix, pipe, "curve")?;
    let expected = output(&graph, pipe)?;
    assert!(
        expected
            .branches
            .values()
            .flatten()
            .any(|value| { matches!(value, Value::Mesh(mesh) if !mesh.triangles.is_empty()) })
    );

    let grouped = cluster::group_nodes(&mut graph, &[helix, pipe], "Spiral tube")?;
    let original_def = definition_id(&graph, grouped);
    assert_eq!(output(&graph, grouped)?, expected);
    let duplicate = duplicate_instance(&mut graph, grouped, [300., 0.])?;
    assert_eq!(definition_id(&graph, duplicate), original_def);
    assert_eq!(output(&graph, duplicate)?, expected);

    let revision = fork_revision(&mut graph, original_def, "Spiral tube", 2)?;
    let bindings = graph.node(grouped).unwrap().inputs.clone();
    let placed = instantiate_bound(&mut graph, revision, [400., 0.], &bindings)?;
    assert_eq!(output(&graph, placed)?, expected);
    retarget_instance(&mut graph, duplicate, revision)?;
    assert_eq!(output(&graph, duplicate)?, expected);
    assert_eq!(definition_id(&graph, grouped), original_def);

    let bytes = persistence::encode_normal_copy(&Project::new("Spiral tube", graph))?;
    let reopened = persistence::decode_project(&bytes)?;
    assert_eq!(output(&reopened.graph, grouped)?, expected);
    assert_eq!(output(&reopened.graph, duplicate)?, expected);
    assert_eq!(output(&reopened.graph, placed)?, expected);
    Ok(())
}

#[test]
fn revision_defaults_and_names_are_independent_and_persist() -> Result<(), String> {
    let mut graph = Graph::default();
    let add = graph.add(K::Add, [0., 0.])?;
    graph
        .node_mut(add)
        .unwrap()
        .params
        .extend([("a".into(), 2.), ("b".into(), 3.)]);
    let original = cluster::group_nodes(&mut graph, &[add], "Adder")?;
    let old = definition_id(&graph, original);
    let revision = fork_revision(&mut graph, old, "Adder", 2)?;
    let before = output(&graph, original)?;
    assert_eq!(before, Tree::single(Value::Number(5.)));
    assert_eq!(public_inputs(&graph, revision)?.len(), 2);
    rename_public_input(&mut graph, revision, "in0", "Offset")?;
    set_numeric_default(&mut graph, revision, "in0", 9.)?;
    let new = instantiate_bound(&mut graph, revision, [100., 0.], &BTreeMap::new())?;
    assert_eq!(output(&graph, new)?, Tree::single(Value::Number(12.)));
    assert_eq!(output(&graph, original)?, before);
    let saved = cluster::export_part(&graph, revision)?;
    let mut other = Graph::default();
    let imported = cluster::import_part(&mut other, saved.as_bytes())?;
    let ports = public_inputs(&other, imported)?;
    assert_eq!(ports[0].label, "Offset");
    assert_eq!(ports[0].default, Some(9.));
    let imported_node = instantiate_bound(&mut other, imported, [0., 0.], &BTreeMap::new())?;
    assert_eq!(
        output(&other, imported_node)?,
        Tree::single(Value::Number(12.))
    );
    Ok(())
}

#[test]
fn nested_required_geometry_is_not_a_numeric_default() -> Result<(), String> {
    let mut graph = Graph::default();
    let circle = graph.add(K::Circle, [0., 0.])?;
    let pipe = graph.add(K::Pipe, [100., 0.])?;
    graph.connect(circle, pipe, "curve")?;
    let inner = cluster::group_nodes(&mut graph, &[pipe], "Tube")?;
    let outer = cluster::group_nodes(&mut graph, &[inner], "Nested tube")?;
    let root = definition_id(&graph, outer);
    let ports = public_inputs(&graph, root)?;
    let required = ports
        .iter()
        .find(|port| port.default.is_none())
        .ok_or("geometry input must be required")?;
    let before = graph.clone();
    assert!(instantiate_bound(&mut graph, root, [300., 0.], &BTreeMap::new()).is_err());
    assert_eq!(graph, before);
    assert!(set_numeric_default(&mut graph, root, &required.key, 1.).is_err());
    assert_eq!(graph, before);

    let bindings = BTreeMap::from([(required.key.clone(), circle)]);
    let placed = instantiate_bound(&mut graph, root, [300., 0.], &bindings)?;
    assert_eq!(output(&graph, placed)?, output(&graph, outer)?);

    let before = graph.clusters.len();
    let revision = fork_revision(&mut graph, root, "Nested tube", 2)?;
    assert_eq!(graph.clusters.len(), before + 2);
    let new_child = graph
        .clusters
        .iter()
        .find(|def| def.id == revision)
        .unwrap()
        .graph
        .nodes[0]
        .cluster
        .unwrap();
    let original_child = graph
        .clusters
        .iter()
        .find(|def| def.id == root)
        .unwrap()
        .graph
        .nodes[0]
        .cluster
        .unwrap();
    assert_ne!(new_child, original_child);
    let new = instantiate_bound(&mut graph, revision, [400., 0.], &bindings)?;
    assert_eq!(output(&graph, new)?, output(&graph, outer)?);
    Ok(())
}

#[test]
fn invalid_bindings_and_incompatible_retarget_are_atomic() -> Result<(), String> {
    let mut graph = Graph::default();
    let a = number(&mut graph, 4.)?;
    let add = graph.add(K::Add, [100., 0.])?;
    graph.connect(a, add, "a")?;
    let grouped = cluster::group_nodes(&mut graph, &[add], "Add")?;
    let old = definition_id(&graph, grouped);
    let revision = fork_revision(&mut graph, old, "Add", 2)?;
    graph
        .clusters
        .iter_mut()
        .find(|def| def.id == revision)
        .unwrap()
        .inputs
        .swap(0, 1);
    let before = graph.clone();
    assert!(retarget_instance(&mut graph, grouped, revision).is_err());
    assert_eq!(graph, before);
    let bad = BTreeMap::from([("in99".to_owned(), a)]);
    assert!(instantiate_bound(&mut graph, old, [200., 0.], &bad).is_err());
    assert_eq!(graph, before);
    let missing = BTreeMap::from([("in0".to_owned(), u64::MAX)]);
    assert!(instantiate_bound(&mut graph, old, [200., 0.], &missing).is_err());
    assert_eq!(graph, before);
    assert!(set_numeric_default(&mut graph, old, "in0", f64::NAN).is_err());
    assert_eq!(graph, before);
    assert!(duplicate_instance(&mut graph, grouped, [f32::NAN, 0.]).is_err());
    assert_eq!(graph, before);
    assert!(fork_revision(&mut graph, old, "Add", 0).is_err());
    assert_eq!(graph, before);
    Ok(())
}

#[test]
fn recursive_definition_cannot_be_reused() -> Result<(), String> {
    let mut graph = Graph::default();
    let add = graph.add(K::Add, [0., 0.])?;
    let inner = cluster::group_nodes(&mut graph, &[add], "Inner")?;
    let outer = cluster::group_nodes(&mut graph, &[inner], "Outer")?;
    let root = definition_id(&graph, outer);
    let def = graph
        .clusters
        .iter_mut()
        .find(|def| def.id == root)
        .unwrap();
    def.graph.nodes[0].cluster = Some(root);
    let before = graph.clone();
    assert!(public_inputs(&graph, root).is_err());
    assert!(fork_revision(&mut graph, root, "Recursive", 2).is_err());
    assert_eq!(graph, before);
    Ok(())
}

#[test]
fn shared_numeric_default_and_existing_wire_are_independent() -> Result<(), String> {
    let mut graph = Graph::default();
    let source = number(&mut graph, 4.)?;
    let add = graph.add(K::Add, [100., 0.])?;
    graph
        .node_mut(add)
        .unwrap()
        .params
        .extend([("a".into(), 2.), ("b".into(), 3.)]);
    graph.connect(source, add, "a")?;
    graph.connect(source, add, "b")?;
    let grouped = cluster::group_nodes(&mut graph, &[add], "Shared")?;
    let def = definition_id(&graph, grouped);
    let ports = public_inputs(&graph, def)?;
    assert_eq!(ports.len(), 1);
    assert_eq!(ports[0].default, None);

    set_numeric_default(&mut graph, def, "in0", 7.)?;
    let standalone = instantiate_bound(&mut graph, def, [200., 0.], &BTreeMap::new())?;
    assert_eq!(
        output(&graph, standalone)?,
        Tree::single(Value::Number(14.))
    );
    assert_eq!(output(&graph, grouped)?, Tree::single(Value::Number(8.)));
    Ok(())
}

#[test]
fn internal_errors_identify_definition_and_do_not_poison_other_instances() -> Result<(), String> {
    let mut graph = Graph::default();
    let div = graph.add(K::Divide, [0., 0.])?;
    let original = cluster::group_nodes(&mut graph, &[div], "Division")?;
    let copy = duplicate_instance(&mut graph, original, [200., 0.])?;
    let def = definition_id(&graph, original);
    let slot = graph
        .clusters
        .iter()
        .find(|d| d.id == def)
        .unwrap()
        .inputs
        .iter()
        .position(|p| p.key == "b")
        .unwrap();
    graph
        .node_mut(copy)
        .unwrap()
        .params
        .insert(format!("in{slot}"), 0.);
    let mut evaluator = Evaluator::default();
    let mut evaluation = evaluator.evaluate(&graph, &|| false);
    let success = evaluation.outputs.remove(&original).unwrap()?;
    assert_eq!(success, Tree::single(Value::Number(0.5)));
    let error = evaluation.outputs.remove(&copy).unwrap().unwrap_err();
    assert!(error.contains("部品「Division」"), "{error}");
    assert!(error.contains("ID"), "{error}");
    Ok(())
}

#[test]
fn nested_nonexistent_public_slot_cannot_be_reused() -> Result<(), String> {
    let mut graph = Graph::default();
    let add = graph.add(K::Add, [0., 0.])?;
    let inner = cluster::group_nodes(&mut graph, &[add], "Inner")?;
    let outer = cluster::group_nodes(&mut graph, &[inner], "Outer")?;
    let root = definition_id(&graph, outer);
    graph
        .clusters
        .iter_mut()
        .find(|def| def.id == root)
        .unwrap()
        .inputs[0]
        .key = "in7".into();
    let before = graph.clone();
    assert!(public_inputs(&graph, root).is_err());
    assert!(instantiate_bound(&mut graph, root, [200., 0.], &BTreeMap::new()).is_err());
    assert_eq!(graph, before);
    Ok(())
}
