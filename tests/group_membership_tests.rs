//! Regression fixtures for selection-based edits of the existing visual groups.
use nodes::annotations::{self, GROUP_COLORS, Group, MAX_GROUP_NAME_BYTES, MembershipEdit};
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind};
use nodes::persistence::Project;
use std::collections::BTreeSet;

#[test]
fn edits_only_the_addressed_group_and_preserve_nodes_and_outputs() {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let b = graph.add(NodeKind::Add, [300., 0.]).unwrap();
    let c = graph.add(NodeKind::Number, [0., 200.]).unwrap();
    graph.connect(a, b, "a").unwrap();
    annotations::add_group(&mut graph, &[a, b], "同名").unwrap();
    annotations::add_group(&mut graph, &[b, c], "同名").unwrap();
    graph.groups[0].color = GROUP_COLORS[4];
    graph.groups[0].name = annotations::truncate_bytes(&"名前\0".repeat(100), MAX_GROUP_NAME_BYTES);
    assert!(!graph.groups[0].name.contains('\0'));
    assert!(graph.groups[0].name.len() <= MAX_GROUP_NAME_BYTES);

    let nodes = graph.nodes.clone();
    let peer = graph.groups[1].clone();
    let name = graph.groups[0].name.clone();
    let before = Evaluator::default().evaluate(&graph, &|| false);
    assert!(annotations::edit_group_members(
        &mut graph,
        0,
        &BTreeSet::from([b, c, 999]),
        MembershipEdit::Add,
    ));
    assert_eq!(graph.groups[0].nodes, vec![a, b, c]);
    assert_eq!(graph.groups[0].name, name);
    assert_eq!(graph.groups[0].color, GROUP_COLORS[4]);
    assert_eq!(graph.groups[1], peer);

    assert!(annotations::edit_group_members(
        &mut graph,
        0,
        &BTreeSet::from([b]),
        MembershipEdit::Remove,
    ));
    assert_eq!(graph.groups[0].nodes, vec![a, c]);
    assert_eq!(graph.groups[1], peer);
    assert_eq!(graph.nodes, nodes);
    graph.validate().unwrap();
    let after = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(before.outputs, after.outputs);

    let project = Project::new("グループ", graph);
    let encoded = serde_json::to_string(&project).unwrap();
    let decoded: Project = serde_json::from_str(&encoded).unwrap();
    decoded.validate().unwrap();
    assert_eq!(project, decoded);
}

#[test]
fn last_removal_dissolves_only_target_and_empty_groups_can_be_reused() {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let b = graph.add(NodeKind::Number, [0., 200.]).unwrap();
    annotations::add_group(&mut graph, &[a], "一時").unwrap();
    annotations::add_group(&mut graph, &[a, b], "共有").unwrap();
    graph.groups.push(Group {
        name: "旧空グループ".into(),
        color: GROUP_COLORS[5],
        nodes: vec![],
        description: String::new(),
        collapsed: false,
    });
    let peer = graph.groups[1].clone();
    let empty = graph.groups[2].clone();
    assert!(annotations::edit_group_members(
        &mut graph,
        0,
        &BTreeSet::from([a]),
        MembershipEdit::Remove,
    ));
    assert_eq!(graph.groups, vec![peer.clone(), empty.clone()]);
    assert!(annotations::edit_group_members(
        &mut graph,
        1,
        &BTreeSet::from([b]),
        MembershipEdit::Add,
    ));
    assert_eq!(graph.groups[1].nodes, vec![b]);
    assert_eq!(graph.groups[1].name, empty.name);
    assert_eq!(graph.groups[1].color, empty.color);
    assert!(!annotations::delete_empty_group(&mut graph, 1));
    assert_eq!(graph.groups[0], peer);
    assert_eq!(graph.nodes.len(), 2);
    graph.validate().unwrap();
}

#[test]
fn invalid_edits_are_noops_and_stale_only_groups_can_be_deleted() {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let b = graph.add(NodeKind::Number, [0., 200.]).unwrap();
    annotations::add_group(&mut graph, &[a], "legacy").unwrap();
    graph.groups[0].nodes.extend([a, 999]);
    graph.groups.push(Group {
        name: "stale".into(),
        color: GROUP_COLORS[2],
        nodes: vec![999],
        description: String::new(),
        collapsed: false,
    });
    let original = graph.clone();
    for (index, ids, edit) in [
        (0, BTreeSet::new(), MembershipEdit::Add),
        (0, BTreeSet::from([a, 999]), MembershipEdit::Add),
        (0, BTreeSet::from([b, 999]), MembershipEdit::Remove),
        (1, BTreeSet::from([999]), MembershipEdit::Remove),
        (99, BTreeSet::from([a]), MembershipEdit::Add),
    ] {
        assert!(!annotations::edit_group_members(
            &mut graph, index, &ids, edit
        ));
        assert_eq!(graph, original);
    }
    assert!(!annotations::delete_empty_group(&mut graph, 0));
    assert!(!annotations::delete_empty_group(&mut graph, 99));
    assert!(annotations::delete_empty_group(&mut graph, 1));
    assert_eq!(graph.groups, vec![original.groups[0].clone()]);
    assert!(annotations::edit_group_members(
        &mut graph,
        0,
        &BTreeSet::from([b]),
        MembershipEdit::Add,
    ));
    assert_eq!(graph.groups[0].nodes, vec![a, b]);
    graph.validate().unwrap();
}
