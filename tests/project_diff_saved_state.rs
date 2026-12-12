use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{Project, decode_project};
use nodes::project_diff::{Class, Scope, compare};

fn reopened(project: &Project) -> Project {
    decode_project(&serde_json::to_vec(project).unwrap()).unwrap()
}

fn numeric_graph() -> (Project, NodeId, NodeId) {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let child = graph.add(NodeKind::Add, [200., 0.]).unwrap();
    graph.connect(source, child, "a").unwrap();
    (Project::new("diff regression", graph), source, child)
}

#[test]
fn fixed_value_changes_are_evaluation_roots_without_exposing_the_snapshot() {
    let (mut before, source, child) = numeric_graph();
    before
        .graph
        .bake_node(source, &Tree::single(Value::Number(12.)))
        .unwrap();
    let before = reopened(&before);
    let mut after = before.clone();
    after.graph.unbake_node(source).unwrap();
    after
        .graph
        .bake_node(source, &Tree::single(Value::Number(34.)))
        .unwrap();
    let after = reopened(&after);

    assert!(!compare(&before, &before, true).unwrap().changed);
    for content_only in [false, true] {
        let report = compare(&before, &after, content_only).unwrap();
        assert!(report.changed);
        assert_eq!(report.change_count, 1);
        assert_eq!(report.evaluation_roots, vec![source]);
        assert_eq!(report.affected_before, vec![source, child]);
        assert_eq!(report.affected_after, vec![source, child]);
        assert!(!report.evaluation_performed);
        let change = &report.changes[0];
        assert_eq!(change.scope, Scope::Node);
        assert_eq!(change.node_id, Some(source));
        assert_eq!(change.field, "baked");
        assert_eq!(change.class, Class::Evaluation);
        assert_eq!(change.operation, "change");
        assert!(change.before.is_none());
        assert!(change.after.is_none());
    }
}

#[test]
fn fixing_and_unfixing_unwired_number_are_detected() {
    let (before, source, child) = numeric_graph();
    let mut after = before.clone();
    after
        .graph
        .bake_node(source, &Tree::single(Value::Number(1.)))
        .unwrap();
    let after = reopened(&after);
    for (old, new, operation) in [(&before, &after, "add"), (&after, &before, "remove")] {
        let report = compare(old, new, true).unwrap();
        assert_eq!(report.change_count, 1);
        assert_eq!(report.changes[0].field, "baked");
        assert_eq!(report.changes[0].operation, operation);
        assert_eq!(report.evaluation_roots, vec![source]);
        assert_eq!(report.affected_after, vec![source, child]);
    }
}

#[test]
fn fixed_signed_zero_is_not_silently_equated() {
    let (before, source, _) = numeric_graph();
    let fixed = |value| {
        let mut project = before.clone();
        project
            .graph
            .bake_node(source, &Tree::single(Value::Number(value)))
            .unwrap();
        reopened(&project)
    };
    let report = compare(&fixed(0.0), &fixed(-0.0), true).unwrap();
    assert_eq!(report.change_count, 1);
    assert_eq!(report.evaluation_roots, vec![source]);
}

#[test]
fn control_panel_order_is_presentation_only() {
    let (mut before, source, _) = numeric_graph();
    let second = before.graph.add(NodeKind::Number, [0., 200.]).unwrap();
    before.controls = vec![source, second];
    let before = reopened(&before);
    let mut after = before.clone();
    after.controls.reverse();
    let after = reopened(&after);
    let report = compare(&before, &after, false).unwrap();
    assert_eq!(report.change_count, 1);
    assert_eq!(report.changes[0].field, "controls");
    assert_eq!(report.changes[0].class, Class::Presentation);
    assert_eq!(report.changes[0].scope, Scope::Project);
    assert!(report.evaluation_roots.is_empty());
    assert!(!compare(&before, &after, true).unwrap().changed);
}
