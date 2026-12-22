//! Independent v1 Cluster interface fixtures, not a new evaluator or graph model.
use nodes::cluster::{self, ClusterDef, ClusterPort};
use nodes::engine::Evaluator;
use nodes::model::{DataType, Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::declared_outputs;
use nodes::persistence::{self, Project};

fn number(graph: &mut Graph, value: f64) -> NodeId {
    let id = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph
        .node_mut(id)
        .unwrap()
        .params
        .insert("value".into(), value);
    id
}

fn subtract(graph: &mut Graph, name: &str, a: f64, b: f64) -> NodeId {
    let id = graph.add(NodeKind::Subtract, [0., 0.]).unwrap();
    let node = graph.node_mut(id).unwrap();
    node.name = name.into();
    node.params.extend([("a".into(), a), ("b".into(), b)]);
    id
}

fn evaluate(graph: &Graph, id: NodeId) -> Result<Tree, String> {
    Evaluator::default()
        .evaluate(graph, &|| false)
        .outputs
        .remove(&id)
        .expect("missing instance result")
}

fn assert_number(graph: &Graph, id: NodeId, expected: f64) {
    assert_eq!(
        evaluate(graph, id).unwrap(),
        Tree::single(Value::Number(expected))
    );
}

// Deliberately authored in B, A order rather than inner NodeSpec order.
// Stored labels are deliberately different from the live canvas labels.
fn reversed_interface() -> (Graph, NodeId) {
    let mut inner = Graph::default();
    let output = subtract(&mut inner, "差分", 17., 4.);
    let mut graph = Graph::default();
    graph.clusters.push(ClusterDef {
        id: 42,
        name: "Ordered difference".into(),
        graph: inner,
        inputs: vec![
            ClusterPort {
                node: output,
                key: "b".into(),
                label: "減数".into(),
                additional_targets: Vec::new(),
            },
            ClusterPort {
                node: output,
                key: "a".into(),
                label: "被減数".into(),
                additional_targets: Vec::new(),
            },
        ],
        output,
    });
    let instance = cluster::instantiate(&mut graph, 42, [0., 0.]).unwrap();
    graph.validate().unwrap();
    (graph, instance)
}

#[test]
fn authored_order_live_names_and_default_overrides() {
    let (mut graph, instance) = reversed_interface();
    let node = graph.node(instance).unwrap();
    let specs = NodeKind::Cluster.spec().inputs;
    assert_eq!(cluster::real_input_count(&graph, node), 2);
    assert_eq!((specs[0].key, specs[1].key), ("in0", "in1"));
    assert_eq!(cluster::input_label(&graph, node, 0, &specs[0]), "差分・B");
    assert_eq!(cluster::input_label(&graph, node, 1, &specs[1]), "差分・A");
    assert_eq!(node.params["in0"], 4.);
    assert_eq!(node.params["in1"], 17.);
    assert!(!cluster::input_needs_link(&graph, node, 0, &specs[0]));
    assert!(!cluster::input_needs_link(&graph, node, 1, &specs[1]));
    assert_number(&graph, instance, 13.);

    graph
        .node_mut(instance)
        .unwrap()
        .params
        .extend([("in0".into(), 9.), ("in1".into(), 23.)]);
    assert_number(&graph, instance, 14.);
    let source = number(&mut graph, 6.);
    graph.connect(source, instance, "in0").unwrap();
    assert_number(&graph, instance, 17.);
    graph.disconnect(instance, "in0");
    assert_number(&graph, instance, 14.);

    let fresh = cluster::instantiate(&mut graph, 42, [100., 0.]).unwrap();
    assert_number(&graph, fresh, 13.);
    assert_number(&graph, instance, 14.);
}

#[test]
fn grouping_order_is_node_id_then_spec_not_selection_order() {
    let mut graph = Graph::default();
    let first = subtract(&mut graph, "先", 17., 4.);
    let second = subtract(&mut graph, "後", 99., 2.);
    graph.connect(first, second, "a").unwrap();

    let mut reordered = graph.clone();
    reordered.nodes.reverse();
    let forward = cluster::group_nodes(&mut graph, &[first, second], "Chain").unwrap();
    let reverse = cluster::group_nodes(&mut reordered, &[second, first], "Chain").unwrap();
    let def = &graph.clusters[0];
    let actual: Vec<_> = def
        .inputs
        .iter()
        .map(|p| (p.node, p.key.as_str(), p.label.as_str()))
        .collect();
    assert_eq!(
        actual,
        [
            (first, "a", "先・A"),
            (first, "b", "先・B"),
            (second, "b", "後・B"),
        ]
    );
    assert_eq!(def.output, second);
    assert_eq!(def.inputs, reordered.clusters[0].inputs);
    assert_number(&graph, forward, 11.);
    assert_number(&reordered, reverse, 11.);
}

#[test]
fn wired_group_preserves_authored_default_after_disconnect() {
    let mut graph = Graph::default();
    let source = number(&mut graph, 31.);
    let inner = subtract(&mut graph, "差分", 17., 4.);
    graph.connect(source, inner, "a").unwrap();
    assert_number(&graph, inner, 27.);

    let grouped = cluster::group_nodes(&mut graph, &[inner], "Difference").unwrap();
    assert_number(&graph, grouped, 27.);
    let def_id = graph.node(grouped).unwrap().cluster.unwrap();
    let fresh = cluster::instantiate(&mut graph, def_id, [100., 0.]).unwrap();
    assert_eq!(graph.node(grouped).unwrap().params["in0"], 17.);
    graph.disconnect(grouped, "in0");
    assert_number(&graph, grouped, 13.);
    assert_number(&graph, fresh, 13.);
}

#[test]
fn v1_boundary_type_metadata_and_required_geometry() {
    let mut graph = Graph::default();
    let inner = graph.add(NodeKind::Move, [0., 0.]).unwrap();
    let instance = cluster::group_nodes(&mut graph, &[inner], "Move").unwrap();
    let def = &graph.clusters[0];
    let node = graph.node(instance).unwrap();
    let specs = NodeKind::Cluster.spec().inputs;
    assert_eq!(cluster::real_input_count(&graph, node), 4);
    assert_eq!(def.inputs[0].key, "geometry");
    assert_eq!(NodeKind::Move.spec().inputs[0].kind, DataType::Geometry);
    assert_eq!(specs[0].kind, DataType::Any);
    assert_eq!(
        cluster::port_default(&graph.clusters, def, &def.inputs[0]),
        None
    );
    assert!(cluster::input_needs_link(&graph, node, 0, &specs[0]));
    assert!(!cluster::input_needs_link(&graph, node, 1, &specs[1]));
    assert!(evaluate(&graph, instance).is_err());

    let point = graph.add(NodeKind::Point, [100., 0.]).unwrap();
    graph.connect(point, instance, "in0").unwrap();
    graph
        .node_mut(instance)
        .unwrap()
        .params
        .insert("in1".into(), 5.);
    graph.validate().unwrap();
    assert_eq!(
        evaluate(&graph, instance).unwrap(),
        Tree::single(Value::Point([5., 0., 0.]))
    );

    // Legacy metadata describes one primary result, not the inner output type.
    let outputs = declared_outputs(NodeKind::Cluster);
    assert_eq!(outputs.len(), 1);
    assert_eq!(outputs[0].id, 0);
    assert_eq!(outputs[0].label, "Result");
    assert_eq!(outputs[0].kind, DataType::Any);
}

#[test]
fn project_and_part_preserve_order_stored_names_and_output_endpoint() {
    let (graph, instance) = reversed_interface();
    let project = Project::new("Interface fixture", graph.clone());
    let bytes = serde_json::to_vec(&project).unwrap();
    let loaded = persistence::decode_project(&bytes).unwrap();
    assert_eq!(loaded.graph, graph);
    assert_number(&loaded.graph, instance, 13.);

    let part = cluster::export_part(&graph, 42).unwrap();
    let parsed = cluster::parse_part(part.as_bytes()).unwrap();
    assert_eq!(parsed.version, 1);
    assert_eq!(parsed.root, 42);
    assert_eq!(parsed.clusters[0].inputs[0].label, "減数");
    assert_eq!(parsed.clusters[0].inputs[1].label, "被減数");
    assert_eq!(parsed.clusters[0].output, graph.clusters[0].output);

    let (mut destination, existing) = reversed_interface();
    let root = cluster::import_part(&mut destination, part.as_bytes()).unwrap();
    assert_ne!(root, 42);
    let imported = destination.clusters.iter().find(|d| d.id == root).unwrap();
    assert_eq!(imported.inputs, graph.clusters[0].inputs);
    assert_eq!(imported.output, graph.clusters[0].output);
    let placed = cluster::instantiate(&mut destination, root, [100., 0.]).unwrap();
    destination.validate().unwrap();
    assert_number(&destination, placed, 13.);
    assert_number(&destination, existing, 13.);
}

#[test]
fn malformed_public_endpoint_import_is_atomic() {
    let (mut graph, _) = reversed_interface();
    let before = graph.clone();
    let part = cluster::export_part(&graph, 42).unwrap();
    let original = cluster::parse_part(part.as_bytes()).unwrap();

    let mut bad_key = original.clone();
    bad_key.clusters[0].inputs[0].key = "not_an_input".into();
    let mut bad_output = original.clone();
    bad_output.clusters[0].output = 999;
    let mut bad_label = original;
    bad_label.clusters[0].inputs[0].label = "x".repeat(513);
    for invalid in [bad_key, bad_output, bad_label] {
        let bytes = serde_json::to_vec(&invalid).unwrap();
        assert!(cluster::parse_part(&bytes).is_err());
        assert!(cluster::import_part(&mut graph, &bytes).is_err());
        assert_eq!(graph, before);
    }
}
