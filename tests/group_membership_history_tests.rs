//! Independent history checks for the existing annotation membership editor.
use nodes::annotations::{self, GROUP_COLORS, MAX_GROUP_NAME_BYTES, MembershipEdit};
use nodes::model::{Graph, NodeKind};
use nodes::persistence::{History, Project};
use std::collections::BTreeSet;

#[test]
fn undo_redo_restores_group_order_metadata_and_membership_after_dissolution() {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let b = graph.add(NodeKind::Add, [300., 0.]).unwrap();
    graph.connect(a, b, "a").unwrap();
    annotations::add_group(&mut graph, &[a], "same").unwrap();
    annotations::add_group(&mut graph, &[a, b], "same").unwrap();
    let mut project = Project::new("group history", graph);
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
        MembershipEdit::Add,
    ));
    assert_eq!(
        project.graph.groups[0].name,
        format!("設計{}", "界".repeat(83))
    );
    assert_eq!(project.graph.groups[0].color, GROUP_COLORS[4]);
    assert_eq!(project.graph.groups[0].nodes, vec![a, b]);
    assert_eq!(project.graph.groups[1], original.graph.groups[1]);
    project.validate().unwrap();
    let expanded = project.clone();

    history.checkpoint(&project);
    assert!(annotations::edit_group_members(
        &mut project.graph,
        0,
        &BTreeSet::from([a, b]),
        MembershipEdit::Remove,
    ));
    assert_eq!(project.graph.groups, vec![original.graph.groups[1].clone()]);
    assert_eq!(project.graph.nodes, original.graph.nodes);
    project.validate().unwrap();
    let dissolved = project.clone();

    assert!(history.undo(&mut project));
    assert_eq!(project, expanded);
    assert!(history.undo(&mut project));
    assert_eq!(project, original);
    assert!(history.redo(&mut project));
    assert_eq!(project, expanded);
    assert!(history.redo(&mut project));
    assert_eq!(project, dissolved);

    // The restored annotation must still use exactly the three existing fields.
    assert!(history.undo(&mut project));
    let json = serde_json::to_value(&project).unwrap();
    let fields = json["graph"]["groups"][0].as_object().unwrap();
    assert_eq!(fields.len(), 3);
    assert!(fields.contains_key("name"));
    assert!(fields.contains_key("color"));
    assert!(fields.contains_key("nodes"));
    let loaded: Project = serde_json::from_value(json).unwrap();
    assert_eq!(loaded, expanded);
}
