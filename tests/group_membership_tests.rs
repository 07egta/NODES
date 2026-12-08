//! Regression coverage for editing existing visual annotation groups.
use nodes::annotations::{self, GROUP_COLORS, Group, GroupMembershipEdit, MAX_GROUP_NAME_BYTES};
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind};
use nodes::persistence::{History, Project};
use std::collections::BTreeSet;

#[test]
fn edits_are_scoped_to_one_overlapping_group_even_with_the_same_name() {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let b = graph.add(NodeKind::Number, [0., 100.]).unwrap();
    let c = graph.add(NodeKind::Add, [300., 0.]).unwrap();
    graph.connect(a, c, "a").unwrap();
    annotations::add_group(&mut graph, &[a, b], "同名").unwrap();
    annotations::add_group(&mut graph, &[b, c], "同名").unwrap();
    let untouched = graph.groups[1].clone();
    let before = graph.clone();
    let mut evaluator = Evaluator::default();
    let expected = evaluator.evaluate(&graph, &|| false).outputs;
    assert!(annotations::edit_group_members(
        &mut graph,
        0,
        &BTreeSet::from([b, c, u64::MAX]),
        GroupMembershipEdit::Add,
    ));
    assert_eq!(graph.groups[0].nodes, vec![a, b, c]);
    assert!(annotations::edit_group_members(
        &mut graph,
        0,
        &BTreeSet::from([b, u64::MAX]),
        GroupMembershipEdit::Remove,
    ));
    assert_eq!(graph.groups[0].nodes, vec![a, c]);
    assert_eq!(graph.groups[0].name, before.groups[0].name);
    assert_eq!(graph.groups[0].color, before.groups[0].color);
    assert_eq!(graph.groups[1], untouched);
    assert_eq!(graph.nodes, before.nodes);
    assert_eq!(graph.next_id, before.next_id);
    assert_eq!(graph.clusters, before.clusters);
    assert_eq!(graph.notes, before.notes);
    graph.validate().unwrap();
    assert_eq!(evaluator.evaluate(&graph, &|| false).outputs, expected);
}

#[test]
fn no_op_leaves_legacy_members_unchanged_and_real_edit_normalizes_only_target() {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let b = graph.add(NodeKind::Number, [0., 100.]).unwrap();
    annotations::add_group(&mut graph, &[a], "legacy").unwrap();
    annotations::add_group(&mut graph, &[b], "other").unwrap();
    graph.groups[0].nodes.extend([a, u64::MAX]);
    graph.groups[1].nodes.push(u64::MAX);
    let before = graph.clone();
    for (index, selection, edit) in [
        (0, BTreeSet::from([a, u64::MAX]), GroupMembershipEdit::Add),
        (0, BTreeSet::from([u64::MAX]), GroupMembershipEdit::Remove),
        (0, BTreeSet::new(), GroupMembershipEdit::Remove),
        (9, BTreeSet::from([b]), GroupMembershipEdit::Add),
    ] {
        assert!(!annotations::edit_group_members(
            &mut graph, index, &selection, edit,
        ));
        assert_eq!(graph, before);
    }
    assert!(annotations::edit_group_members(
        &mut graph,
        0,
        &BTreeSet::from([b]),
        GroupMembershipEdit::Add,
    ));
    assert_eq!(graph.groups[0].nodes, vec![a, b]);
    assert_eq!(graph.groups[1], before.groups[1]);
    graph.validate().unwrap();
}

#[test]
fn empty_group_creation_is_rejected_and_last_member_removal_keeps_other_groups() {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    assert!(annotations::add_group(&mut graph, &[], "empty").is_err());
    graph.groups.push(Group {
        name: "legacy empty".into(),
        color: GROUP_COLORS[0],
        nodes: vec![],
    });
    annotations::add_group(&mut graph, &[a], "other").unwrap();
    let before = graph.clone();
    graph.validate().unwrap();
    assert!(!annotations::edit_group_members(
        &mut graph,
        0,
        &BTreeSet::from([a]),
        GroupMembershipEdit::Remove,
    ));
    assert_eq!(graph, before);
    assert!(annotations::edit_group_members(
        &mut graph,
        0,
        &BTreeSet::from([a]),
        GroupMembershipEdit::Add,
    ));
    assert_eq!(graph.groups[0].nodes, vec![a]);
    assert!(annotations::edit_group_members(
        &mut graph,
        0,
        &BTreeSet::from([a]),
        GroupMembershipEdit::Remove,
    ));
    assert_eq!(graph.groups, vec![before.groups[1].clone()]);
    assert_eq!(graph.nodes, before.nodes);
    graph.validate().unwrap();
}

#[test]
fn edited_name_color_and_membership_round_trip_and_history_keep_existing_schema() {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let b = graph.add(NodeKind::Number, [0., 100.]).unwrap();
    annotations::add_group(&mut graph, &[a], "original").unwrap();
    let mut project = Project::new("group fixture", graph);
    let original = project.clone();
    let mut history = History::default();
    history.checkpoint(&project);
    let name = format!("設計\0{}", "界".repeat(MAX_GROUP_NAME_BYTES));
    project.graph.groups[0].name = annotations::truncate_bytes(&name, MAX_GROUP_NAME_BYTES);
    project.graph.groups[0].color = GROUP_COLORS[4];
    assert!(annotations::edit_group_members(
        &mut project.graph,
        0,
        &BTreeSet::from([b]),
        GroupMembershipEdit::Add,
    ));
    project.validate().unwrap();
    let group = &project.graph.groups[0];
    assert_eq!(group.name, format!("設計{}", "界".repeat(83)));
    assert_eq!(group.color, GROUP_COLORS[4]);
    let json = serde_json::to_value(&project).unwrap();
    let fields = json["graph"]["groups"][0].as_object().unwrap();
    assert_eq!(fields.len(), 3);
    assert!(fields.contains_key("name"));
    assert!(fields.contains_key("color"));
    assert!(fields.contains_key("nodes"));
    let loaded: Project = serde_json::from_value(json).unwrap();
    assert_eq!(loaded, project);
    let edited = project.clone();
    assert!(history.undo(&mut project));
    assert_eq!(project, original);
    assert!(history.redo(&mut project));
    assert_eq!(project, edited);
}
