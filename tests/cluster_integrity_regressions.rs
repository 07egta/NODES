//! Integrity regressions for nested defaults, loops and `.morphpart` validation.
use nodes::annotations::{Group, MAX_GROUP_NAME_BYTES};
use nodes::cluster::boundary::ClusterBoundary;
use nodes::cluster::{self, ClusterDef, ClusterPort, ClusterTarget};
use nodes::cluster_reuse;
use nodes::engine::{Evaluator, Outputs};
use nodes::model::{Baked, Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::PRIMARY_PORT;
use nodes::persistence::Project;
use std::collections::BTreeMap;
use std::sync::Arc;

fn port(node: NodeId, key: &str) -> ClusterPort {
    ClusterPort {
        node,
        key: key.into(),
        label: key.into(),
        additional_targets: Vec::new(),
    }
}

fn evaluate(graph: &Graph, id: NodeId) -> Result<Tree, String> {
    Evaluator::default()
        .evaluate(graph, &|| false)
        .outputs
        .get(&id)
        .cloned()
        .ok_or_else(|| "missing output".to_owned())?
}

fn nested_cluster_fixture() -> Result<(Graph, NodeId), String> {
    let mut inner = Graph::default();
    let add = inner.add(NodeKind::Add, [0., 0.])?;
    inner
        .node_mut(add)
        .ok_or("missing add")?
        .params
        .extend([("a".into(), 5.), ("b".into(), 7.)]);
    let child = ClusterDef {
        id: 1,
        name: "Child".into(),
        graph: inner,
        inputs: vec![port(add, "a"), port(add, "b")],
        output: add,
    };

    let mut outer_inner = Graph::default();
    let nested = outer_inner.add(NodeKind::Cluster, [0., 0.])?;
    let nested_node = outer_inner.node_mut(nested).ok_or("missing nested")?;
    nested_node.cluster = Some(1);
    // No explicit override: the nested instance inherits Child's defaults.
    nested_node.params.clear();
    let parent = ClusterDef {
        id: 2,
        name: "Parent".into(),
        graph: outer_inner,
        inputs: vec![port(nested, "in0"), port(nested, "in1")],
        output: nested,
    };

    let mut graph = Graph::default();
    graph.clusters.extend([child, parent]);
    let instance = cluster::instantiate(&mut graph, 2, [100., 0.])?;
    graph.validate()?;
    Ok((graph, instance))
}

#[test]
fn nested_cluster_defaults_flow_through_evaluation_ui_and_grouping() -> Result<(), String> {
    let (mut graph, instance) = nested_cluster_fixture()?;
    let specs = NodeKind::Cluster.spec().inputs;
    {
        let node = graph.node(instance).ok_or("missing instance")?;
        let parent = &graph.clusters[1];
        assert_eq!(
            cluster::port_default(&graph.clusters, parent, &parent.inputs[0]),
            Some(5.)
        );
        assert_eq!(
            cluster::port_default(&graph.clusters, parent, &parent.inputs[1]),
            Some(7.)
        );
        assert!(!cluster::input_needs_link(&graph, node, 0, &specs[0]));
        assert_eq!(cluster::input_default(&graph, node, 0, &specs[0]), Some(5.));
        assert_eq!(cluster::input_default(&graph, node, 1, &specs[1]), Some(7.));
    }
    let ports = cluster_reuse::public_inputs(&graph, 2)?;
    assert_eq!(ports[0].default, Some(5.));
    assert_eq!(ports[1].default, Some(7.));
    assert_eq!(
        evaluate(&graph, instance)?,
        Tree::single(Value::Number(12.))
    );

    // An explicit target setting overrides the nested definition default.
    let parent = graph
        .clusters
        .iter_mut()
        .find(|def| def.id == 2)
        .ok_or("missing parent")?;
    let nested = parent.inputs[0].node;
    parent
        .graph
        .node_mut(nested)
        .ok_or("missing nested")?
        .params
        .insert("in0".into(), 9.);
    graph.validate()?;
    assert_eq!(
        cluster_reuse::public_inputs(&graph, 2)?[0].default,
        Some(9.)
    );
    let fresh = cluster::instantiate(&mut graph, 2, [300., 0.])?;
    assert_eq!(evaluate(&graph, fresh)?, Tree::single(Value::Number(16.)));
    assert_eq!(
        evaluate(&graph, instance)?,
        Tree::single(Value::Number(12.))
    );

    // Grouping a nested instance keeps the resolved defaults on the new slot.
    let grouped = cluster::group_nodes(&mut graph, &[fresh], "Outer")?;
    let grouped_node = graph.node(grouped).ok_or("missing grouped")?;
    assert_eq!(grouped_node.params.get("in0"), Some(&9.));
    assert_eq!(grouped_node.params.get("in1"), Some(&7.));
    assert_eq!(evaluate(&graph, grouped)?, Tree::single(Value::Number(16.)));
    assert_eq!(
        evaluate(&graph, instance)?,
        Tree::single(Value::Number(12.))
    );
    Ok(())
}

#[test]
fn nested_loop_defaults_flow_through_evaluation_and_public_interface() -> Result<(), String> {
    let mut inner = Graph::default();
    let add = inner.add(NodeKind::Add, [0., 0.])?;
    inner
        .node_mut(add)
        .ok_or("missing add")?
        .params
        .extend([("a".into(), 5.), ("b".into(), 7.)]);
    let child = ClusterDef {
        id: 1,
        name: "Step".into(),
        graph: inner,
        inputs: vec![port(add, "a"), port(add, "b")],
        output: add,
    };

    let mut outer_inner = Graph::default();
    let looped = outer_inner.add(NodeKind::ClusterLoop, [0., 0.])?;
    let loop_node = outer_inner.node_mut(looped).ok_or("missing loop")?;
    loop_node.cluster = Some(1);
    loop_node.params.clear();
    loop_node.params.insert(cluster::LOOP_COUNT_KEY.into(), 2.);
    let outer = ClusterDef {
        id: 2,
        name: "Repeat".into(),
        graph: outer_inner,
        inputs: vec![port(looped, "in0"), port(looped, "in1")],
        output: looped,
    };

    let mut graph = Graph::default();
    graph.clusters.extend([child, outer]);
    let instance = cluster::instantiate(&mut graph, 2, [100., 0.])?;
    graph.validate()?;

    let specs = NodeKind::Cluster.spec().inputs;
    let node = graph.node(instance).ok_or("missing instance")?;
    assert!(!cluster::input_needs_link(&graph, node, 0, &specs[0]));
    assert_eq!(cluster::input_default(&graph, node, 0, &specs[0]), Some(5.));
    assert_eq!(cluster::input_default(&graph, node, 1, &specs[1]), Some(7.));
    let ports = cluster_reuse::public_inputs(&graph, 2)?;
    assert_eq!(ports[0].default, Some(5.));
    assert_eq!(ports[1].default, Some(7.));
    // Start at 5, adding 7 twice.
    assert_eq!(
        evaluate(&graph, instance)?,
        Tree::single(Value::Number(19.))
    );
    Ok(())
}

#[test]
fn conflicting_nested_defaults_require_a_connection() -> Result<(), String> {
    let mut inner = Graph::default();
    let add = inner.add(NodeKind::Add, [0., 0.])?;
    inner
        .node_mut(add)
        .ok_or("missing add")?
        .params
        .extend([("a".into(), 5.), ("b".into(), 7.)]);
    let child = ClusterDef {
        id: 1,
        name: "Child".into(),
        graph: inner,
        inputs: vec![port(add, "a"), port(add, "b")],
        output: add,
    };

    let mut outer_inner = Graph::default();
    let first = outer_inner.add(NodeKind::Cluster, [0., 0.])?;
    let second = outer_inner.add(NodeKind::Cluster, [200., 0.])?;
    {
        let first_node = outer_inner.node_mut(first).ok_or("missing first")?;
        first_node.cluster = Some(1);
        first_node.params.clear();
    }
    {
        let second_node = outer_inner.node_mut(second).ok_or("missing second")?;
        second_node.cluster = Some(1);
        second_node.params.clear();
        second_node.params.insert("in0".into(), 6.);
    }
    let shared = ClusterPort {
        node: first,
        key: "in0".into(),
        label: "shared".into(),
        additional_targets: vec![ClusterTarget {
            node: second,
            key: "in0".into(),
        }],
    };
    let parent = ClusterDef {
        id: 2,
        name: "Parent".into(),
        graph: outer_inner,
        inputs: vec![shared],
        output: first,
    };

    let mut graph = Graph::default();
    graph.clusters.extend([child, parent]);
    let instance = cluster::instantiate(&mut graph, 2, [300., 0.])?;
    graph.validate()?;

    let specs = NodeKind::Cluster.spec().inputs;
    let node = graph.node(instance).ok_or("missing instance")?;
    assert_eq!(
        cluster::port_default(
            &graph.clusters,
            &graph.clusters[1],
            &graph.clusters[1].inputs[0]
        ),
        None
    );
    assert_eq!(cluster::input_default(&graph, node, 0, &specs[0]), None);
    assert!(cluster::input_needs_link(&graph, node, 0, &specs[0]));
    assert_eq!(cluster_reuse::public_inputs(&graph, 2)?[0].default, None);
    let error = evaluate(&graph, instance).unwrap_err();
    assert!(error.contains("接続"), "{error}");
    Ok(())
}

#[test]
fn boundary_evaluation_uses_resolved_nested_defaults() -> Result<(), String> {
    let (mut graph, instance) = nested_cluster_fixture()?;
    // Force the boundary (not stored instance parameters) to resolve the defaults.
    let node = graph.node_mut(instance).ok_or("missing instance")?;
    node.params.remove("in0");
    node.params.remove("in1");
    let parent = graph
        .clusters
        .iter()
        .find(|def| def.id == 2)
        .ok_or("missing parent")?
        .clone();
    let boundary = ClusterBoundary::legacy(&parent)?;
    let results = boundary.call(&graph, instance, &Outputs::new(), &|| false)?;
    let tree = results
        .get(&PRIMARY_PORT)
        .and_then(|result| result.as_ref().ok())
        .ok_or("missing boundary output")?;
    assert_eq!(
        tree,
        &Tree::single(Value::Number(12.)),
        "boundary must use Child's 5 and 7, not the static 0 placeholder"
    );
    Ok(())
}

fn wrapping_def(id: u64, child: u64) -> Result<ClusterDef, String> {
    let mut inner = Graph::default();
    let nested = inner.add(NodeKind::Cluster, [0., 0.])?;
    let node = inner.node_mut(nested).ok_or("missing nested")?;
    node.cluster = Some(child);
    node.params.clear();
    Ok(ClusterDef {
        id,
        name: format!("Wrap{id}"),
        graph: inner,
        inputs: vec![port(nested, "in0")],
        output: nested,
    })
}

#[test]
fn recursive_default_resolver_terminates_on_cycles_and_excessive_depth() -> Result<(), String> {
    // Self-reference: without the stack guard this recursion never ends.
    let mut inner = Graph::default();
    let self_node = inner.add(NodeKind::Cluster, [0., 0.])?;
    inner
        .node_mut(self_node)
        .ok_or("missing self node")?
        .cluster = Some(1);
    let self_def = ClusterDef {
        id: 1,
        name: "Self".into(),
        graph: inner,
        inputs: vec![port(self_node, "in0")],
        output: self_node,
    };
    let self_defs = vec![self_def];
    assert_eq!(
        cluster::port_default_at(&self_defs, &self_defs[0], 0),
        None,
        "a cycle is a required connection, not a value"
    );

    // A legal chain of MAX_CLUSTER_DEPTH definitions still resolves the leaf default.
    let mut leaf_inner = Graph::default();
    let add = leaf_inner.add(NodeKind::Add, [0., 0.])?;
    leaf_inner
        .node_mut(add)
        .ok_or("missing add")?
        .params
        .extend([("a".into(), 5.), ("b".into(), 7.)]);
    let mut defs = vec![ClusterDef {
        id: 1,
        name: "Leaf".into(),
        graph: leaf_inner,
        inputs: vec![port(add, "a"), port(add, "b")],
        output: add,
    }];
    for id in 2..=cluster::MAX_CLUSTER_DEPTH as u64 {
        defs.push(wrapping_def(id, id - 1)?);
    }
    let root = defs.last().ok_or("missing root")?;
    assert_eq!(cluster::port_default_at(&defs, root, 0), Some(5.));

    // One link deeper exceeds the documented limit and degrades to "link required".
    let extra = cluster::MAX_CLUSTER_DEPTH as u64 + 1;
    defs.push(wrapping_def(extra, extra - 1)?);
    let root = defs.last().ok_or("missing over-deep root")?;
    assert_eq!(cluster::port_default_at(&defs, root, 0), None);
    Ok(())
}

#[test]
fn cluster_loop_empty_definition_loads_but_cannot_run() -> Result<(), String> {
    let mut inner = Graph::default();
    let add = inner.add(NodeKind::Add, [0., 0.])?;
    inner
        .node_mut(add)
        .ok_or("missing add")?
        .params
        .extend([("a".into(), 5.), ("b".into(), 7.)]);
    let step = ClusterDef {
        id: 1,
        name: "Step".into(),
        graph: inner,
        inputs: vec![port(add, "a"), port(add, "b")],
        output: add,
    };

    let mut graph = Graph::default();
    graph.clusters.push(step);
    let looped = cluster::instantiate_loop(&mut graph, 1, [0., 0.])?;
    let source = graph.add(NodeKind::Number, [100., 0.])?;
    graph.validate()?;

    // A direct wire to an undeclared slot of a loop node is rejected.
    let mut invalid = graph.clone();
    invalid
        .node_mut(looped)
        .ok_or("missing loop")?
        .inputs
        .insert("in2".into(), source);
    let error = invalid.validate().unwrap_err();
    assert!(error.contains("in2"), "{error}");

    // A public port targeting an undeclared loop slot is rejected too.
    let mut outer_inner = Graph::default();
    let nested_loop = outer_inner.add(NodeKind::ClusterLoop, [0., 0.])?;
    let nested_loop_node = outer_inner
        .node_mut(nested_loop)
        .ok_or("missing nested loop")?;
    nested_loop_node.cluster = Some(1);
    nested_loop_node
        .params
        .insert(cluster::LOOP_COUNT_KEY.into(), 1.);
    let mut invalid_outer = graph.clone();
    invalid_outer.clusters.push(ClusterDef {
        id: 2,
        name: "Outer".into(),
        graph: outer_inner,
        inputs: vec![port(nested_loop, "in2")],
        output: nested_loop,
    });
    let error = invalid_outer.validate().unwrap_err();
    assert!(error.contains("in2") && error.contains("Outer"), "{error}");

    // An empty definition is valid on its own, and a loop that references it must stay
    // loadable: early builds allowed this shape and a saved project can also lose the
    // last input of a definition after the loop was placed. Only running it is invalid.
    let mut empty_inner = Graph::default();
    let constant = empty_inner.add(NodeKind::Number, [0., 0.])?;
    let constant_def = ClusterDef {
        id: 2,
        name: "Constant".into(),
        graph: empty_inner,
        inputs: Vec::new(),
        output: constant,
    };
    let mut unused = Graph::default();
    unused.clusters.push(constant_def.clone());
    unused.validate()?;

    let mut tolerant = graph;
    tolerant.clusters.push(constant_def);
    let empty_loop = tolerant.add(NodeKind::ClusterLoop, [200., 0.])?;
    let empty_loop_node = tolerant.node_mut(empty_loop).ok_or("missing empty loop")?;
    empty_loop_node.cluster = Some(2);
    empty_loop_node
        .params
        .insert(cluster::LOOP_COUNT_KEY.into(), 1.);
    // Project load deserializes, then validates; Graph::validate is the step that
    // used to reject this shape.
    let encoded = serde_json::to_string(&tolerant).map_err(|e| e.to_string())?;
    let loaded: Graph = serde_json::from_str(&encoded).map_err(|e| e.to_string())?;
    loaded.validate()?;
    assert_eq!(loaded.nodes.len(), tolerant.nodes.len());

    // An active loop still refuses to run without a state port.
    let error = evaluate(&tolerant, empty_loop).unwrap_err();
    assert!(error.contains("入力 1"), "{error}");
    // Creating a fresh loop from the UI is rejected up front.
    assert!(cluster::instantiate_loop(&mut tolerant, 2, [0., 0.]).is_err());
    Ok(())
}

#[test]
fn part_validation_rejects_corrupt_annotations_and_baked_payloads_atomically() -> Result<(), String>
{
    // A valid baked definition still parses.
    let mut baked_source = Graph::default();
    let number = baked_source.add(NodeKind::Number, [0., 0.])?;
    let baked_instance = cluster::group_nodes(&mut baked_source, &[number], "Fixed")?;
    let baked_def = baked_source
        .node(baked_instance)
        .ok_or("missing baked instance")?
        .cluster
        .ok_or("missing baked definition")?;
    let fixed_node = baked_source
        .clusters
        .iter()
        .find(|def| def.id == baked_def)
        .ok_or("missing definition")?
        .output;
    baked_source
        .clusters
        .iter_mut()
        .find(|def| def.id == baked_def)
        .ok_or("missing definition")?
        .graph
        .bake_node(fixed_node, &Tree::single(Value::Number(3.)))?;
    Project::new("Fixed part", baked_source.clone()).validate()?;
    let exported = cluster::export_part(&baked_source, baked_def)?;
    assert!(cluster::parse_part(exported.as_bytes()).is_ok());

    let mut source = Graph::default();
    let number = source.add(NodeKind::Number, [0., 0.])?;
    let instance = cluster::group_nodes(&mut source, &[number], "Baked")?;
    let def = source
        .node(instance)
        .ok_or("missing instance")?
        .cluster
        .ok_or("missing definition")?;
    let valid = cluster::export_part(&source, def)?;
    let original: cluster::PartFile = serde_json::from_str(&valid).map_err(|e| e.to_string())?;

    let mut bad_baked = original.clone();
    bad_baked.clusters[0].graph.nodes[0].baked = Some(Baked {
        inputs: BTreeMap::new(),
        data: Arc::new(serde_json::json!("not-a-tree")),
    });

    let mut bad_group = original;
    let output = bad_group.clusters[0].output;
    bad_group.clusters[0].graph.groups.push(Group {
        name: "x".repeat(MAX_GROUP_NAME_BYTES + 1),
        color: [92, 160, 140],
        nodes: vec![output],
        description: String::new(),
        collapsed: false,
    });

    for invalid in [bad_baked, bad_group] {
        let bytes = serde_json::to_vec(&invalid).map_err(|e| e.to_string())?;
        let error = cluster::parse_part(&bytes).unwrap_err();
        assert!(error.contains("部品「Baked」"), "{error}");
        let mut destination = source.clone();
        let before = destination.clone();
        assert!(cluster::import_part(&mut destination, &bytes).is_err());
        assert_eq!(destination, before);
    }
    Ok(())
}
