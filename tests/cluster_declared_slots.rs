//! Concrete nested Cluster slots are not the static eight-slot NodeSpec.
use nodes::cluster::{self, ClusterDef, ClusterPort, ClusterTarget};
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{self, Project};

fn port(node: NodeId, key: &str) -> ClusterPort {
    ClusterPort {
        node,
        key: key.into(),
        label: key.into(),
        additional_targets: Vec::new(),
    }
}

// Child(x, y) = (x + y) * x. Parent(y, x) deliberately reverses
// the public slot order. Child's x also fans out to two inner targets.
fn fixture() -> Result<(Graph, NodeId, NodeId), String> {
    let mut inner = Graph::default();
    let add = inner.add(NodeKind::Add, [0., 0.])?;
    let multiply = inner.add(NodeKind::Multiply, [200., 0.])?;
    inner.connect(add, multiply, "a")?;
    let mut x = port(add, "a");
    x.additional_targets.push(ClusterTarget {
        node: multiply,
        key: "b".into(),
    });
    let child = ClusterDef {
        id: 1,
        name: "Child".into(),
        graph: inner,
        inputs: vec![x, port(add, "b")],
        output: multiply,
    };

    let mut outer = Graph::default();
    let nested = outer.add(NodeKind::Cluster, [0., 0.])?;
    let node = outer.node_mut(nested).ok_or("missing nested node")?;
    node.cluster = Some(1);
    node.name = "Child instance".into();
    let parent = ClusterDef {
        id: 2,
        name: "Parent".into(),
        graph: outer,
        inputs: vec![port(nested, "in1"), port(nested, "in0")],
        output: nested,
    };

    let mut graph = Graph::default();
    graph.clusters.extend([child, parent]);
    let series = graph.add(NodeKind::Series, [0., 0.])?;
    graph
        .node_mut(series)
        .ok_or("missing series")?
        .params
        .extend([
            ("count".into(), 2.),
            ("start".into(), 2.),
            ("step".into(), 1.),
        ]);
    let graft = graph.add(NodeKind::Graft, [100., 0.])?;
    graph.connect(series, graft, "geometry")?;
    let number = graph.add(NodeKind::Number, [0., 100.])?;
    graph
        .node_mut(number)
        .ok_or("missing number")?
        .params
        .insert("value".into(), 4.);
    let instance = cluster::instantiate(&mut graph, 2, [300., 0.])?;
    graph.connect(number, instance, "in0")?;
    graph.connect(graft, instance, "in1")?;
    graph.validate()?;
    Ok((graph, instance, nested))
}

#[test]
fn reversed_nested_slots_fan_out_and_preserve_tree_paths_after_reload() -> Result<(), String> {
    let (graph, instance, _) = fixture()?;
    let bytes = serde_json::to_vec(&Project::new("Nested slots", graph.clone()))
        .map_err(|e| e.to_string())?;
    let reopened = persistence::decode_project(&bytes)?;
    let expected = Tree {
        branches: [
            (vec![0, 0], vec![Value::Number(12.)]),
            (vec![0, 1], vec![Value::Number(21.)]),
        ]
        .into(),
    };
    for candidate in [&graph, &reopened.graph] {
        let result = Evaluator::default().evaluate(candidate, &|| false);
        assert_eq!(result.outputs.get(&instance), Some(&Ok(expected.clone())));
    }
    Ok(())
}

#[test]
fn rejects_undeclared_primary_and_fanout_targets() -> Result<(), String> {
    let (graph, _, nested) = fixture()?;
    let mut invalid = graph.clone();
    invalid.clusters[1].inputs[0].key = "in7".into();
    let error = invalid.validate().err().ok_or("accepted primary target")?;
    assert!(error.contains("Parent") && error.contains("in7"));

    let mut invalid = graph;
    invalid.clusters[1].inputs[0]
        .additional_targets
        .push(ClusterTarget {
            node: nested,
            key: "in7".into(),
        });
    let error = invalid.validate().err().ok_or("accepted fanout target")?;
    assert!(error.contains("Parent") && error.contains("in7"));
    Ok(())
}

#[test]
fn rejects_direct_wires_to_undeclared_root_and_inner_slots() -> Result<(), String> {
    let (graph, instance, nested) = fixture()?;
    let mut invalid = graph.clone();
    let node = invalid.node_mut(instance).ok_or("missing instance")?;
    let source = *node.inputs.get("in0").ok_or("missing source")?;
    node.inputs.insert("in7".into(), source);
    let error = invalid.validate().err().ok_or("accepted root wire")?;
    assert!(error.contains("Parent") && error.contains("in7"));

    let mut invalid = graph;
    let outer = &mut invalid.clusters[1].graph;
    let source = outer.add(NodeKind::Number, [0., 100.])?;
    outer
        .node_mut(nested)
        .ok_or("missing nested node")?
        .inputs
        .insert("in7".into(), source);
    let error = invalid.validate().err().ok_or("accepted nested wire")?;
    assert!(error.contains("Parent") && error.contains("in7"));
    Ok(())
}

#[test]
fn malformed_part_rejected_before_import_changes_destination() -> Result<(), String> {
    let (mut graph, _, _) = fixture()?;
    let valid = cluster::export_part(&graph, 2)?;
    let mut file: cluster::PartFile =
        serde_json::from_str(&valid).map_err(|e| e.to_string())?;
    let parent = file
        .clusters
        .iter_mut()
        .find(|def| def.id == 2)
        .ok_or("missing parent")?;
    parent.inputs[0].key = "in7".into();
    let bytes = serde_json::to_vec(&file).map_err(|e| e.to_string())?;
    let before = graph.clone();
    assert!(cluster::parse_part(&bytes).is_err());
    assert!(cluster::import_part(&mut graph, &bytes).is_err());
    assert_eq!(graph, before);
    Ok(())
}

#[test]
fn nested_kernel_error_names_both_definition_levels() -> Result<(), String> {
    let (mut graph, instance, _) = fixture()?;
    let child = &mut graph.clusters[0];
    let divide = child.graph.add(NodeKind::Divide, [400., 0.])?;
    child.graph.connect(child.output, divide, "a")?;
    child
        .graph
        .node_mut(divide)
        .ok_or("missing divide")?
        .params
        .insert("b".into(), 0.);
    child.output = divide;
    graph.validate()?;
    let error = Evaluator::default()
        .evaluate(&graph, &|| false)
        .outputs
        .remove(&instance)
        .ok_or("missing cluster result")?
        .err()
        .ok_or("division by zero succeeded")?;
    assert!(error.contains("Parent") && error.contains("Child"));
    Ok(())
}
