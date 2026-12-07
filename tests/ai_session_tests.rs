use nodes::ai_session::{
    Action, Error, MAX_AUDIT_EVENTS, MAX_PENDING_PREVIEWS, Permissions, Session,
};
use nodes::graph_api;
use nodes::model::Graph;
use nodes::persistence::{History, Project};
use std::sync::atomic::{AtomicBool, Ordering};

const EDIT: Permissions = Permissions {
    read: true,
    edit: true,
    export: false,
};
const SET: &[u8] =
    br#"{"api_version":1,"edits":[{"op":"set","node":"0","input":"value","value":9}]}"#;
const DELETE: &[u8] = br#"{"api_version":1,"edits":[{"op":"remove","node":"0"}]}"#;
const EMPTY: &[u8] = br#"{"api_version":1,"edits":[]}"#;

fn session() -> Session {
    let request =
        graph_api::parse_request(include_bytes!("../examples/interop/ai-add.json")).unwrap();
    Session::new(graph_api::build(&request).unwrap(), History::default()).unwrap()
}

fn bytes(session: &Session) -> Vec<u8> {
    serde_json::to_vec(session.host_project()).unwrap()
}

#[test]
fn grants_are_separate_and_default_deny() {
    let mut doc = session();
    let none = doc.grant(Permissions::default()).unwrap();
    assert_eq!(doc.inspect(&none).unwrap_err(), Error::Forbidden);
    let reader = doc
        .grant(Permissions {
            read: true,
            ..Permissions::default()
        })
        .unwrap();
    assert_eq!(doc.inspect(&reader).unwrap().nodes.len(), 3);
    assert_eq!(
        doc.preview(&reader, 0, SET, &|| false).unwrap_err(),
        Error::Forbidden
    );
    assert_eq!(
        doc.export_snapshot(&reader, 0).unwrap_err(),
        Error::Forbidden
    );
    let edit_only = doc
        .grant(Permissions {
            edit: true,
            ..Permissions::default()
        })
        .unwrap();
    assert_eq!(
        doc.preview(&edit_only, 0, SET, &|| false).unwrap_err(),
        Error::Forbidden
    );
    let exporter = doc
        .grant(Permissions {
            read: true,
            export: true,
            edit: false,
        })
        .unwrap();
    assert!(doc.export_snapshot(&exporter, 0).is_ok());
    assert_eq!(
        doc.preview(&exporter, 0, SET, &|| false).unwrap_err(),
        Error::Forbidden
    );
    let editor = doc.grant(EDIT).unwrap();
    assert_eq!(
        doc.export_snapshot(&editor, 0).unwrap_err(),
        Error::Forbidden
    );
}

#[test]
fn foreign_grants_and_previews_cannot_cross_documents() {
    let mut a = session();
    let mut b = session();
    let ga = a.grant(EDIT).unwrap();
    let gb = b.grant(EDIT).unwrap();
    assert_eq!(b.inspect(&ga).unwrap_err(), Error::WrongSession);
    let plan = a.preview(&ga, 0, SET, &|| false).unwrap();
    let original = bytes(&b);
    assert_eq!(
        b.commit(&gb, plan, None, &|| false).unwrap_err(),
        Error::WrongSession
    );
    assert_eq!(bytes(&b), original);
    assert!(!b.host_undo().unwrap());
}

#[test]
fn revocation_and_grant_identity_are_checked_at_commit() {
    let mut doc = session();
    let editor = doc.grant(EDIT).unwrap();
    let second = doc.grant(EDIT).unwrap();
    let original = bytes(&doc);
    let plan = doc.preview(&editor, 0, SET, &|| false).unwrap();
    assert_eq!(
        doc.commit(&second, plan, None, &|| false).unwrap_err(),
        Error::WrongGrant
    );
    let plan = doc.preview(&editor, 0, SET, &|| false).unwrap();
    doc.revoke_all();
    let renewed = doc.grant(EDIT).unwrap();
    assert_eq!(doc.inspect(&editor).unwrap_err(), Error::WrongSession);
    assert_eq!(
        doc.commit(&renewed, plan, None, &|| false).unwrap_err(),
        Error::WrongSession
    );
    assert_eq!(bytes(&doc), original);
    assert_eq!(doc.revision(), 0);
}

#[test]
fn destructive_cascade_requires_exact_preview_approval() {
    let mut doc = session();
    let grant = doc.grant(EDIT).unwrap();
    let original = bytes(&doc);
    let plan = doc.preview(&grant, 0, DELETE, &|| false).unwrap();
    assert!(plan.requires_approval());
    assert!(plan.report().affected_before.contains(&2));
    assert_eq!(
        doc.commit(&grant, plan, None, &|| false).unwrap_err(),
        Error::ApprovalRequired
    );
    assert_eq!(bytes(&doc), original);
    let plan = doc.preview(&grant, 0, DELETE, &|| false).unwrap();
    let other = doc.preview(&grant, 0, DELETE, &|| false).unwrap();
    let approval = doc.approve(&grant, &other).unwrap();
    assert_eq!(
        doc.commit(&grant, plan, Some(approval), &|| false)
            .unwrap_err(),
        Error::WrongApproval
    );
    assert_eq!(bytes(&doc), original);
    let approval = doc.approve(&grant, &other).unwrap();
    let result = doc
        .commit(&grant, other, Some(approval), &|| false)
        .unwrap();
    assert!(result.changed);
    assert_eq!(result.revision, 1);
    assert!(doc.host_project().graph.node(0).is_none());
    assert!(
        !doc.host_project()
            .graph
            .node(2)
            .unwrap()
            .inputs
            .contains_key("a")
    );
    assert!(doc.host_undo().unwrap());
    assert_eq!(bytes(&doc), original);
    assert!(!doc.host_undo().unwrap());
    assert!(doc.host_redo().unwrap());
    assert!(doc.host_project().graph.node(0).is_none());
    assert_eq!(doc.revision(), 3);
}

#[test]
fn replacing_a_wire_is_destructive_even_without_remove_operation() {
    let mut doc = session();
    let grant = doc.grant(EDIT).unwrap();
    let request =
        br#"{"api_version":1,"edits":[{"op":"connect","from":"1","to":"2","input":"a"}]}"#;
    let plan = doc.preview(&grant, 0, request, &|| false).unwrap();
    assert!(plan.requires_approval());
    assert_eq!(
        doc.commit(&grant, plan, None, &|| false).unwrap_err(),
        Error::ApprovalRequired
    );
    assert_eq!(doc.host_project().graph.node(2).unwrap().inputs["a"], 0);
}

#[test]
fn revision_conflicts_cover_other_commits_host_edits_and_undo_aba() {
    let mut doc = session();
    let grant = doc.grant(EDIT).unwrap();
    let old = doc.preview(&grant, 0, SET, &|| false).unwrap();
    let concurrent = doc.preview(&grant, 0, SET, &|| false).unwrap();
    doc.commit(&grant, concurrent, None, &|| false).unwrap();
    assert_eq!(
        doc.commit(&grant, old, None, &|| false).unwrap_err(),
        Error::StaleRevision
    );
    let old = doc.preview(&grant, 1, EMPTY, &|| false).unwrap();
    let mut candidate = doc.host_project().clone();
    candidate.name = "Host change".into();
    assert!(doc.host_edit(candidate).unwrap());
    assert!(doc.host_undo().unwrap());
    assert_eq!(
        doc.commit(&grant, old, None, &|| false).unwrap_err(),
        Error::StaleRevision
    );
    assert_eq!(doc.revision(), 3);
}

#[test]
fn malformed_and_partial_batches_never_mutate_history() {
    let mut doc = session();
    let grant = doc.grant(EDIT).unwrap();
    let original = bytes(&doc);
    let partial = br#"{"api_version":1,"edits":[
        {"op":"set","node":"0","input":"value","value":42},
        {"op":"connect","from":"2","to":"2","input":"a"}]}"#;
    assert_eq!(
        doc.preview(&grant, 0, partial, &|| false).unwrap_err(),
        Error::InvalidEdit
    );
    let forbidden =
        br#"{"api_version":1,"edits":[{"op":"add","alias":"s","kind":"script","position":[0,0]}]}"#;
    assert_eq!(
        doc.preview(&grant, 0, forbidden, &|| false).unwrap_err(),
        Error::InvalidEdit
    );
    let unknown = br#"{"api_version":1,"edits":[],"path":"/private/settings.json"}"#;
    assert_eq!(
        doc.preview(&grant, 0, unknown, &|| false).unwrap_err(),
        Error::InvalidRequest
    );
    assert_eq!(bytes(&doc), original);
    assert_eq!(doc.revision(), 0);
    assert!(!doc.host_undo().unwrap());
    assert!(!doc.host_redo().unwrap());
}

#[test]
fn evaluation_failure_and_cancellation_never_publish() {
    let mut doc = session();
    let grant = doc.grant(EDIT).unwrap();
    let original = bytes(&doc);
    let divide_by_zero = br#"{"api_version":1,"edits":[
        {"op":"add","alias":"division","kind":"divide","position":[0,0]},
        {"op":"set","node":"division","input":"b","value":0}]}"#;
    assert_eq!(
        doc.preview(&grant, 0, divide_by_zero, &|| false)
            .unwrap_err(),
        Error::EvaluationFailed
    );
    let cancelled = AtomicBool::new(false);
    // Cancellation happens after the initial check; no candidate may publish.
    let stop = || cancelled.swap(true, Ordering::Relaxed);
    assert_eq!(
        doc.preview(&grant, 0, SET, &stop).unwrap_err(),
        Error::Cancelled
    );
    let plan = doc.preview(&grant, 0, SET, &|| false).unwrap();
    assert_eq!(
        doc.commit(&grant, plan, None, &|| true).unwrap_err(),
        Error::Cancelled
    );
    let plan = doc.preview(&grant, 0, SET, &|| false).unwrap();
    doc.discard(&grant, plan).unwrap();
    assert_eq!(bytes(&doc), original);
    assert_eq!(doc.revision(), 0);
    assert!(!doc.host_undo().unwrap());
}

#[test]
fn atomic_batch_undo_redo_and_noop_preserve_native_history() {
    let mut doc = session();
    let grant = doc.grant(EDIT).unwrap();
    let original = bytes(&doc);
    let batch = br#"{"api_version":1,"edits":[
        {"op":"set","node":"0","input":"value","value":9},
        {"op":"set","node":"1","input":"value","value":2}]}"#;
    let plan = doc.preview(&grant, 0, batch, &|| false).unwrap();
    assert!(!plan.requires_approval());
    doc.commit(&grant, plan, None, &|| false).unwrap();
    let edited = bytes(&doc);
    assert_ne!(original, edited);
    assert!(doc.host_undo().unwrap());
    assert_eq!(bytes(&doc), original);
    let no_op = doc.preview(&grant, 2, EMPTY, &|| false).unwrap();
    assert!(!doc.commit(&grant, no_op, None, &|| false).unwrap().changed);
    assert_eq!(doc.revision(), 2);
    assert!(!doc.host_undo().unwrap());
    assert!(doc.host_redo().unwrap());
    assert_eq!(bytes(&doc), edited);
}

#[test]
fn audit_is_bounded_and_does_not_echo_untrusted_payloads() {
    let mut doc = Session::new(
        Project::new("private name", Graph::default()),
        History::default(),
    )
    .unwrap();
    let grant = doc.grant(EDIT).unwrap();
    let invalid = br#"{"api_version":1,"edits":[],"private":"SECRET"}"#;
    assert!(doc.preview(&grant, 0, invalid, &|| false).is_err());
    let event = doc.audit().back().unwrap();
    assert_eq!(event.action, Action::Preview);
    assert_eq!(event.error, Some(Error::InvalidRequest));
    let log = serde_json::to_string(doc.audit()).unwrap();
    assert!(!log.contains("SECRET"));
    assert!(!log.contains("private name"));
    for _ in 0..MAX_AUDIT_EVENTS {
        doc.inspect(&grant).unwrap();
    }
    assert_eq!(doc.audit().len(), MAX_AUDIT_EVENTS);
    assert_eq!(
        doc.audit().back().unwrap().sequence - doc.audit().front().unwrap().sequence,
        (MAX_AUDIT_EVENTS - 1) as u64
    );
}

#[test]
fn oversized_and_unsafe_graphs_fail_closed() {
    let mut doc = session();
    let grant = doc.grant(EDIT).unwrap();
    let oversized = vec![b' '; nodes::ai_session::MAX_AI_REQUEST_BYTES + 1];
    assert_eq!(
        doc.preview(&grant, 0, &oversized, &|| false).unwrap_err(),
        Error::Limit
    );
    let mut graph = Graph::default();
    graph.add(nodes::model::NodeKind::Script, [0., 0.]).unwrap();
    let mut unsafe_doc = Session::new(Project::new("script", graph), History::default()).unwrap();
    let grant = unsafe_doc.grant(EDIT).unwrap();
    assert_eq!(
        unsafe_doc.preview(&grant, 0, EMPTY, &|| false).unwrap_err(),
        Error::UnsafeProject
    );
}

#[test]
fn revoking_one_grant_invalidates_its_preview_without_revoking_other_clients() {
    let mut doc = session();
    let editor = doc.grant(EDIT).unwrap();
    let other = doc.grant(EDIT).unwrap();
    let original = bytes(&doc);
    let revoked_plan = doc.preview(&editor, 0, SET, &|| false).unwrap();
    let other_plan = doc.preview(&other, 0, SET, &|| false).unwrap();
    let mut foreign = session();
    let unrelated = foreign.grant(EDIT).unwrap();
    assert_eq!(doc.revoke(&unrelated), Err(Error::WrongSession));
    doc.revoke(&editor).unwrap();
    assert_eq!(doc.inspect(&editor).unwrap_err(), Error::Forbidden);
    assert_eq!(
        doc.commit(&editor, revoked_plan, None, &|| false)
            .unwrap_err(),
        Error::Forbidden
    );
    assert_eq!(bytes(&doc), original);
    assert_eq!(doc.revision(), 0);
    assert!(!doc.host_undo().unwrap());
    assert!(
        doc.commit(&other, other_plan, None, &|| false)
            .unwrap()
            .changed
    );
    assert!(foreign.inspect(&unrelated).is_ok());
}

#[test]
fn preview_discloses_added_node_values_and_redacts_private_debug() {
    let mut doc = session();
    let grant = doc.grant(EDIT).unwrap();
    let mut project = doc.host_project().clone();
    project.name = "PRIVATE_DOCUMENT_NAME".into();
    assert!(doc.host_edit(project).unwrap());
    let request = br#"{"api_version":1,"edits":[
        {"op":"add","alias":"PRIVATE_ALIAS","kind":"number","position":[32,64]},
        {"op":"set","node":"PRIVATE_ALIAS","input":"value","value":7}]}"#;
    let plan = doc.preview(&grant, 1, request, &|| false).unwrap();
    assert_eq!(plan.added_nodes().len(), 1);
    let added = &plan.added_nodes()[0];
    assert_eq!(added.id, plan.aliases()["PRIVATE_ALIAS"]);
    assert_eq!(added.params["value"], 7.0);
    assert_eq!(added.position, [32.0, 64.0]);
    assert!(plan.removed_nodes().is_empty());
    let debug = format!("{plan:?}");
    assert!(!debug.contains("PRIVATE_DOCUMENT_NAME"));
    assert!(!debug.contains("PRIVATE_ALIAS"));
    doc.discard(&grant, plan).unwrap();

    let plan = doc.preview(&grant, 1, DELETE, &|| false).unwrap();
    assert_eq!(plan.removed_nodes().len(), 1);
    assert_eq!(plan.removed_nodes()[0].id, 0);
    assert!(plan.requires_approval());
}

#[test]
fn cascading_group_removal_is_reviewed_and_undo_restores_membership() {
    let mut doc = session();
    let grant = doc.grant(EDIT).unwrap();
    let mut project = doc.host_project().clone();
    nodes::annotations::add_group(&mut project.graph, &[0], "PRIVATE_GROUP").unwrap();
    nodes::annotations::add_group(&mut project.graph, &[0, 1], "mixed").unwrap();
    nodes::annotations::add_group(&mut project.graph, &[2], "untouched").unwrap();
    assert!(doc.host_edit(project).unwrap());
    let original = bytes(&doc);

    let plan = doc.preview(&grant, 1, DELETE, &|| false).unwrap();
    assert!(plan.requires_approval());
    let review = plan.group_review().unwrap();
    assert_eq!(review.before.len(), 3);
    assert_eq!(review.before[0].members, vec![0]);
    assert_eq!(review.before[1].members, vec![0, 1]);
    assert_eq!(review.before[2].members, vec![2]);
    assert_eq!(review.after.len(), 2);
    assert_eq!(review.after[0].index, 0);
    assert_eq!(review.after[0].members, vec![1]);
    assert_eq!(review.after[1].index, 1);
    assert_eq!(review.after[1].members, vec![2]);
    assert!(
        !serde_json::to_string(review)
            .unwrap()
            .contains("PRIVATE_GROUP")
    );
    assert_eq!(bytes(&doc), original);

    let approval = doc.approve(&grant, &plan).unwrap();
    doc.commit(&grant, plan, Some(approval), &|| false)
        .unwrap();
    let edited = bytes(&doc);
    assert_eq!(doc.host_project().graph.groups[0].name, "mixed");
    assert!(doc.host_undo().unwrap());
    assert_eq!(bytes(&doc), original);
    assert!(doc.host_redo().unwrap());
    assert_eq!(bytes(&doc), edited);
}

#[test]
fn retained_previews_are_bounded_and_slots_release_on_every_exit() {
    let mut doc = session();
    let grant = doc.grant(EDIT).unwrap();
    let original = bytes(&doc);
    let mut pending = Vec::new();
    for _ in 0..MAX_PENDING_PREVIEWS {
        pending.push(doc.preview(&grant, 0, SET, &|| false).unwrap());
    }
    assert_eq!(
        doc.preview(&grant, 0, SET, &|| false).unwrap_err(),
        Error::Limit
    );
    drop(pending.pop().unwrap());
    assert_eq!(
        doc.preview(&grant, 0, SET, &|| true).unwrap_err(),
        Error::Cancelled
    );
    pending.push(doc.preview(&grant, 0, SET, &|| false).unwrap());
    doc.revoke_all();
    let grant = doc.grant(EDIT).unwrap();
    // Revocation does not release memory still owned by the dispatcher.
    assert_eq!(
        doc.preview(&grant, 0, SET, &|| false).unwrap_err(),
        Error::Limit
    );
    let stale = pending.pop().unwrap();
    assert_eq!(
        doc.commit(&grant, stale, None, &|| false).unwrap_err(),
        Error::WrongSession
    );
    let plan = doc.preview(&grant, 0, SET, &|| false).unwrap();
    doc.discard(&grant, plan).unwrap();
    let plan = doc.preview(&grant, 0, SET, &|| false).unwrap();
    assert_eq!(
        doc.commit(&grant, plan, None, &|| true).unwrap_err(),
        Error::Cancelled
    );
    assert!(doc.preview(&grant, 0, SET, &|| false).is_ok());
    assert_eq!(bytes(&doc), original);
    assert_eq!(doc.revision(), 0);
    assert!(!doc.host_undo().unwrap());
}
