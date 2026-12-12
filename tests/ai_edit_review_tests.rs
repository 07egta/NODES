use nodes::ai_edit_review::{Category, Decision, Review, ReviewRow};
use nodes::ai_session::{Error, Grant, Permissions, Session};
use nodes::graph_api;
use nodes::model::{NodeId, Tree, Value};
use nodes::persistence::History;
use serde_json::json;

const BASE: &[u8] = include_bytes!("fixtures/ai_edit_review/base.json");
const MIXED: &[u8] = include_bytes!("fixtures/ai_edit_review/mixed.json");
const ORDINARY: &[u8] =
    br#"{"api_version":1,"edits":[{"op":"set","node":"1","input":"value","value":8}]}"#;

fn setup() -> (Session, Grant) {
    let project = graph_api::build(&graph_api::parse_request(BASE).unwrap()).unwrap();
    let mut session = Session::new(project, History::default()).unwrap();
    let grant = session
        .grant(Permissions {
            read: true,
            edit: true,
            export: false,
        })
        .unwrap();
    (session, grant)
}

fn snapshot(session: &Session) -> Vec<u8> {
    serde_json::to_vec(session.host_project()).unwrap()
}

fn row<'a>(review: &'a Review, category: Category, node: NodeId, field: &str) -> &'a ReviewRow {
    let matches: Vec<_> = review
        .rows()
        .iter()
        .filter(|r| r.category == category && r.node_id == Some(node) && r.field == field)
        .collect();
    assert_eq!(matches.len(), 1, "{category:?} #{node} {field}");
    matches[0]
}

#[test]
fn mixed_preview_discloses_all_lifecycle_edges_and_literal_values() {
    let (mut session, grant) = setup();
    let before = snapshot(&session);
    let review = Review::prepare(&mut session, &grant, 0, MIXED, &|| false).unwrap();
    for id in [6, 7] {
        let entry = row(&review, Category::NodeAdded, id, "node");
        assert!(entry.before.is_none());
        assert!(entry.after.is_some());
    }
    for id in [3, 5] {
        let entry = row(&review, Category::NodeRemoved, id, "node");
        assert!(entry.before.is_some());
        assert!(entry.after.is_none());
    }
    for (id, field, old, new) in [
        (2, "inputs.a", Some(0), Some(6)),
        (4, "inputs.b", Some(3), None),
        (5, "inputs.a", Some(3), None),
        (5, "inputs.b", Some(1), None),
        (7, "inputs.a", None, Some(6)),
        (7, "inputs.b", None, Some(0)),
    ] {
        let entry = row(&review, Category::Wire, id, field);
        assert_eq!(entry.before, old.map(|id| json!(id)));
        assert_eq!(entry.after, new.map(|id| json!(id)));
    }
    assert_eq!(
        review
            .rows()
            .iter()
            .filter(|r| r.category == Category::Wire)
            .count(),
        6
    );
    let entry = row(&review, Category::Parameter, 1, "params.value");
    assert_eq!(entry.before, Some(json!(3.0)));
    assert_eq!(entry.after, Some(json!(5.0)));
    let entry = row(&review, Category::Parameter, 6, "params.value");
    assert_eq!(entry.before, None);
    assert_eq!(entry.after, Some(json!(7.0)));
    let entry = row(&review, Category::Parameter, 3, "params.value");
    assert_eq!(entry.before, Some(json!(11.0)));
    assert_eq!(entry.after, None);
    assert!(review.affected_before().contains(&4));
    assert!(review.affected_after().contains(&7));
    assert_eq!(snapshot(&session), before);
    assert_eq!(session.revision(), 0);

    let result = review
        .finish(&mut session, &grant, Decision::Apply, &|| false)
        .unwrap()
        .unwrap();
    assert!(result.changed);
    assert_eq!(result.revision, 1);
    let graph = &session.host_project().graph;
    assert!(graph.node(3).is_none());
    assert!(graph.node(5).is_none());
    assert_eq!(graph.node(2).unwrap().inputs["a"], 6);
    assert!(!graph.node(4).unwrap().inputs.contains_key("b"));
    assert_eq!(graph.node(7).unwrap().inputs["a"], 6);
    assert_eq!(graph.node(7).unwrap().inputs["b"], 0);
    let evaluation = graph_api::evaluate(graph, &|| false).unwrap();
    assert_eq!(
        evaluation.outputs[&2],
        Ok(Tree::single(Value::Number(12.0)))
    );
    assert_eq!(evaluation.outputs[&7], Ok(Tree::single(Value::Number(9.0))));
    assert!(session.host_undo().unwrap());
    assert_eq!(snapshot(&session), before);
    assert!(!session.host_undo().unwrap());
}

#[test]
fn unapproved_ordinary_and_destructive_edits_leave_document_untouched() {
    let (mut session, grant) = setup();
    let before = snapshot(&session);
    for request in [ORDINARY, MIXED] {
        let review = Review::prepare(&mut session, &grant, 0, request, &|| false).unwrap();
        assert_eq!(snapshot(&session), before);
        assert!(
            review
                .finish(&mut session, &grant, Decision::Reject, &|| false)
                .unwrap()
                .is_none()
        );
        let abandoned = Review::prepare(&mut session, &grant, 0, request, &|| false).unwrap();
        drop(abandoned);
        assert_eq!(snapshot(&session), before);
        assert_eq!(session.revision(), 0);
    }
    assert!(!session.host_undo().unwrap());
    assert!(!session.host_redo().unwrap());
}

#[test]
fn stale_reviews_fail_even_after_native_undo_restores_identical_content() {
    let (mut session, grant) = setup();
    let before = snapshot(&session);
    let old = Review::prepare(&mut session, &grant, 0, MIXED, &|| false).unwrap();
    let other = Review::prepare(&mut session, &grant, 0, ORDINARY, &|| false).unwrap();
    other
        .finish(&mut session, &grant, Decision::Apply, &|| false)
        .unwrap();
    let edited = snapshot(&session);
    assert_ne!(edited, before);
    let ordinary_stale = Review::prepare(&mut session, &grant, 1, ORDINARY, &|| false).unwrap();
    assert!(session.host_undo().unwrap());
    assert_eq!(snapshot(&session), before);
    assert_eq!(session.revision(), 2);
    for review in [old, ordinary_stale] {
        assert_eq!(
            review
                .finish(&mut session, &grant, Decision::Apply, &|| false)
                .unwrap_err(),
            Error::StaleRevision
        );
        assert_eq!(snapshot(&session), before);
        assert_eq!(session.revision(), 2);
    }
    assert!(matches!(
        Review::prepare(&mut session, &grant, 0, MIXED, &|| false),
        Err(Error::StaleRevision)
    ));
    assert!(session.host_redo().unwrap());
    assert_eq!(snapshot(&session), edited);
}

#[test]
fn rejected_invalid_and_cancelled_reviews_cannot_publish() {
    let (mut session, grant) = setup();
    let before = snapshot(&session);
    let invalid = br#"{"api_version":1,"edits":[
        {"op":"set","node":"1","input":"value","value":8},
        {"op":"connect","from":"2","to":"2","input":"a"}]}"#;
    assert!(matches!(
        Review::prepare(&mut session, &grant, 0, invalid, &|| false),
        Err(Error::InvalidEdit)
    ));
    let review = Review::prepare(&mut session, &grant, 0, MIXED, &|| false).unwrap();
    assert_eq!(
        review
            .finish(&mut session, &grant, Decision::Apply, &|| true)
            .unwrap_err(),
        Error::Cancelled
    );
    assert_eq!(snapshot(&session), before);
    assert_eq!(session.revision(), 0);
    assert!(!session.host_undo().unwrap());
}

#[test]
fn drawing_review_is_not_approval_and_stale_render_is_inert() {
    let (mut session, grant) = setup();
    let review = Review::prepare(&mut session, &grant, 0, MIXED, &|| false).unwrap();
    let before = snapshot(&session);
    let ctx = eframe::egui::Context::default();
    for revision in [0, 1] {
        let _ = ctx.run(Default::default(), |ctx| {
            eframe::egui::CentralPanel::default().show(ctx, |ui| {
                assert_eq!(review.show(ui, revision), None);
            });
        });
    }
    assert_eq!(snapshot(&session), before);
    assert_eq!(session.revision(), 0);
}
