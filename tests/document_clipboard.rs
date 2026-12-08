use nodes::{
    annotations::{self, Group, MAX_GROUPS},
    cluster::{self, ClusterDef},
    graph_clipboard::{GraphClipboard, PortClipboard, duplicate_selection},
    model::{Graph, NodeId, NodeKind, Tree, Value},
    multi_port::{PortEvaluator, PortProject, PortRef, X_PORT, Z_PORT},
    persistence::Project,
};
use std::collections::BTreeSet;

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn ids(set: BTreeSet<NodeId>) -> Vec<NodeId> {
    set.into_iter().collect()
}

#[test]
fn normal_cross_document_paste_and_duplicate_preserve_only_intended_members() {
    let mut source = Graph::default();
    let outside = add(&mut source, NodeKind::Number);
    let a = add(&mut source, NodeKind::Add);
    let b = add(&mut source, NodeKind::Multiply);
    source.connect(outside, a, "a").unwrap();
    source.connect(a, b, "a").unwrap();
    annotations::add_group(&mut source, &[outside, a, b], "outer").unwrap();
    annotations::add_group(&mut source, &[b], "inner").unwrap();
    source.groups[0].nodes.extend([999, a]);
    source
        .bake_node(b, &Tree::single(Value::Number(23.)))
        .unwrap();
    let before = source.clone();
    let selected = BTreeSet::from([a, b]);
    let fragment = GraphClipboard::capture(&source, &selected).unwrap();
    let mut target = Graph::default();
    let sentinel = add(&mut target, NodeKind::Number);
    assert_eq!(sentinel, outside);
    annotations::add_group(&mut target, &[sentinel], "destination").unwrap();
    target.groups[0].nodes.push(target.next_id);
    let original = target.node(sentinel).unwrap().clone();

    for _ in 0..2 {
        let copied = ids(fragment.paste(&mut target, [20., 40.]).unwrap());
        let [a2, b2] = <[NodeId; 2]>::try_from(copied).unwrap();
        assert!(!target.node(a2).unwrap().inputs.contains_key("a"));
        assert_eq!(
            target.node(b2).unwrap().baked.as_ref().unwrap().inputs["a"],
            a2
        );
        target.unbake_node(b2).unwrap();
        assert_eq!(target.node(b2).unwrap().inputs["a"], a2);
        let groups = &target.groups[target.groups.len() - 2..];
        assert_eq!(groups[0].nodes, vec![a2, b2]);
        assert_eq!(groups[0].color, before.groups[0].color);
        assert_eq!(groups[0].name, "outer");
        assert_eq!(groups[1].nodes, vec![b2]);
        target.validate().unwrap();
    }
    assert_eq!(target.groups[0].nodes, vec![sentinel]);
    assert_eq!(target.node(sentinel).unwrap(), &original);
    assert_eq!(source, before);
    let duplicated = ids(duplicate_selection(&mut source, &selected, [0., 200.]).unwrap());
    assert_eq!(source.node(duplicated[0]).unwrap().inputs["a"], outside);
    source.unbake_node(duplicated[1]).unwrap();
    assert_eq!(
        source.node(duplicated[1]).unwrap().inputs["a"],
        duplicated[0]
    );
    assert_eq!(source.groups[2].nodes, duplicated);
    assert_eq!(source.groups[0], before.groups[0]);
}

#[test]
fn group_capacity_and_id_exhaustion_leave_destination_unchanged() {
    let mut source = Graph::default();
    let a = add(&mut source, NodeKind::Number);
    annotations::add_group(&mut source, &[a], "group").unwrap();
    let fragment = GraphClipboard::capture(&source, &BTreeSet::from([a])).unwrap();
    let mut target = Graph::default();
    let b = add(&mut target, NodeKind::Number);
    target.groups = vec![
        Group {
            name: "existing".into(),
            color: [1, 2, 3],
            nodes: vec![b],
        };
        MAX_GROUPS
    ];
    let before = target.clone();
    assert!(fragment.paste(&mut target, [0.; 2]).is_err());
    assert_eq!(target, before);
    target.groups.clear();
    target.next_id = NodeId::MAX;
    let before = target.clone();
    assert!(fragment.paste(&mut target, [0.; 2]).is_err());
    assert_eq!(target, before);
}

fn with_cluster(value: f64) -> (Graph, NodeId) {
    let mut inner = Graph::default();
    let output = add(&mut inner, NodeKind::Number);
    inner
        .node_mut(output)
        .unwrap()
        .params
        .insert("value".into(), value);
    let mut graph = Graph::default();
    graph.clusters.push(ClusterDef {
        id: 7,
        name: "part".into(),
        graph: inner,
        inputs: vec![],
        output,
    });
    let instance = cluster::instantiate(&mut graph, 7, [0.; 2]).unwrap();
    graph.validate().unwrap();
    (graph, instance)
}

#[test]
fn same_numeric_cluster_id_cannot_bind_to_a_different_definition() {
    let (source, id) = with_cluster(1.);
    let fragment = GraphClipboard::capture(&source, &BTreeSet::from([id])).unwrap();
    let (mut wrong, _) = with_cluster(2.);
    let before = wrong.clone();
    assert!(fragment.paste(&mut wrong, [0.; 2]).is_err());
    assert_eq!(wrong, before);
    let mut missing = Graph::default();
    assert!(fragment.paste(&mut missing, [0.; 2]).is_err());
    assert_eq!(missing, Graph::default());
    let (mut matching, _) = with_cluster(1.);
    let copied = ids(fragment.paste(&mut matching, [0.; 2]).unwrap())[0];
    assert_eq!(matching.node(copied).unwrap().cluster, Some(7));
    assert_eq!(matching.clusters, source.clusters);
}

#[test]
fn signed_zero_cluster_definition_collision_is_rejected_without_edit() {
    let (source, id) = with_cluster(-0.);
    let (mut target, _) = with_cluster(0.);
    let fragment = GraphClipboard::capture(&source, &BTreeSet::from([id])).unwrap();
    let before = serde_json::to_vec(&target).unwrap();
    assert!(fragment.paste(&mut target, [0.; 2]).is_err());
    assert_eq!(serde_json::to_vec(&target).unwrap(), before);
}

#[test]
fn tagged_cross_document_preserves_exact_xyz_ports_order_and_values() {
    let mut graph = Graph::default();
    let point = add(&mut graph, NodeKind::Point);
    let x = add(&mut graph, NodeKind::Add);
    let z = add(&mut graph, NodeKind::Add);
    let outside = add(&mut graph, NodeKind::Number);
    for (key, value) in [("x", 2.), ("z", 19.)] {
        graph
            .node_mut(point)
            .unwrap()
            .params
            .insert(key.into(), value);
    }
    for id in [x, z] {
        graph.node_mut(id).unwrap().params.insert("b".into(), 100.);
    }
    annotations::add_group(&mut graph, &[point, x, z], "XYZ").unwrap();
    let mut source = PortProject::from_legacy(Project::new("source", graph)).unwrap();
    for (id, port) in [(z, Z_PORT), (x, X_PORT)] {
        source
            .connect(PortRef { node: point, port }, id, "a")
            .unwrap();
    }
    source.connect(PortRef::primary(outside), x, "b").unwrap();
    let original = source.encode().unwrap();
    let selection = BTreeSet::from([point, x, z]);
    let fragment = PortClipboard::capture(&source, &selection).unwrap();

    let mut graph = Graph::default();
    let existing = add(&mut graph, NodeKind::Number);
    let other = add(&mut graph, NodeKind::Add);
    graph.connect(existing, other, "a").unwrap();
    let mut target = PortProject::from_legacy(Project::new("target", graph)).unwrap();
    let existing_wires = target.wires.clone();
    let copied = ids(fragment.paste(&mut target, [300., 100.]).unwrap());
    let [p2, x2, z2] = <[NodeId; 3]>::try_from(copied).unwrap();
    assert_eq!(&target.wires[..1], existing_wires.as_slice());
    assert_eq!(target.wires.len(), 3);
    assert_eq!(target.wires[1].from.node, p2);
    assert_eq!(target.wires[1].from.port, Z_PORT);
    assert_eq!(target.wires[1].to, z2);
    assert_eq!(target.wires[2].from.node, p2);
    assert_eq!(target.wires[2].from.port, X_PORT);
    assert_eq!(target.wires[2].to, x2);
    assert_eq!(target.project.graph.groups[0].nodes, vec![p2, x2, z2]);
    let reopened = PortProject::decode(&target.encode().unwrap()).unwrap();
    assert_eq!(reopened, target);
    let result = PortEvaluator::default()
        .evaluate(
            &reopened,
            &[PortRef::primary(x2), PortRef::primary(z2)],
            &|| false,
        )
        .unwrap();
    let scalar = |id| {
        result.outputs[&PortRef::primary(id)]
            .as_ref()
            .unwrap()
            .branches
            .values()
            .flatten()
            .next()
            .unwrap()
            .number()
            .unwrap()
    };
    assert_eq!([scalar(x2), scalar(z2)], [102., 119.]);
    assert_eq!(source.encode().unwrap(), original);

    let copied =
        ids(PortClipboard::duplicate_selection(&mut source, &selection, [0., 400.]).unwrap());
    assert_eq!(source.wires[3].from.port, Z_PORT);
    assert_eq!(source.wires[3].to, copied[2]);
    assert_eq!(source.wires[4].from.port, X_PORT);
    assert_eq!(source.wires[4].to, copied[1]);
    assert_eq!(source.wires[5].from, PortRef::primary(outside));
    assert_eq!(source.wires[5].to, copied[1]);
    source.validate().unwrap();

    target.project.graph.next_id = NodeId::MAX;
    let exhausted = target.clone();
    assert!(fragment.paste(&mut target, [0.; 2]).is_err());
    assert_eq!(target, exhausted);
}
