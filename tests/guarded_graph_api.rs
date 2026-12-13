use nodes::graph_api::guarded::{self, Policy, Stamp};
use nodes::graph_api::{self, Request};
use nodes::model::{Graph, NodeKind};
use std::collections::BTreeSet;

const STAMP: Stamp = Stamp {
    session: 7,
    revision: 42,
};

fn request(edits: &str) -> Request {
    graph_api::parse_request(format!(r#"{{"api_version":1,"edits":{edits}}}"#).as_bytes()).unwrap()
}

fn sample() -> Graph {
    graph_api::build(
        &graph_api::parse_request(include_bytes!("../examples/interop/ai-add.json")).unwrap(),
    )
    .unwrap()
    .graph
}

fn policy(ids: &[u64]) -> Policy {
    Policy {
        writable_existing: ids.iter().copied().collect::<BTreeSet<_>>(),
        ..Policy::default()
    }
}

fn snapshot(graph: &Graph) -> Vec<u8> {
    serde_json::to_vec(graph).unwrap()
}

#[test]
fn preview_then_commit_and_evaluate() {
    let mut g = sample();
    let before = snapshot(&g);
    let p = policy(&[0, 2]);
    let r = request(r#"[{"op":"set","node":"0","input":"value","value":8}]"#);
    let prepared = guarded::prepare(&g, STAMP, &r, &p, &|| false).unwrap();
    assert_eq!(snapshot(&g), before);
    assert!(prepared.evaluated());
    assert_eq!(prepared.report().affected_after, vec![0, 2]);
    prepared.commit(&mut g, STAMP, &p, &|| false).unwrap();
    assert_eq!(g.node(0).unwrap().params["value"], 8.);
}

#[test]
fn default_denies_existing_and_new_writes() {
    let g = sample();
    let p = Policy::default();
    for edits in [
        r#"[{"op":"move","node":"0","position":[5,5]}]"#,
        r#"[{"op":"add","alias":"new","kind":"number","position":[0,0]}]"#,
    ] {
        assert!(guarded::prepare(&g, STAMP, &request(edits), &p, &|| false).is_err());
    }
}

#[test]
fn transitive_scope_and_noop_outside_scope_rejected() {
    let g = sample();
    let p = policy(&[0]);
    let before = snapshot(&g);
    let r = request(r#"[{"op":"set","node":"0","input":"value","value":8}]"#);
    let e = guarded::prepare(&g, STAMP, &r, &p, &|| false)
        .err()
        .unwrap();
    assert_eq!(e.code, "scope");
    let r = request(r#"[{"op":"set","node":"1","input":"value","value":5}]"#);
    assert!(guarded::prepare(&g, STAMP, &r, &p, &|| false).is_err());
    assert_eq!(snapshot(&g), before);
}

#[test]
fn destructive_actions_need_explicit_permission() {
    let g = sample();
    let p = policy(&[0, 1, 2]);
    for edits in [
        r#"[{"op":"remove","node":"0"}]"#,
        r#"[{"op":"disconnect","to":"2","input":"a"}]"#,
        r#"[{"op":"connect","from":"1","to":"2","input":"a"}]"#,
    ] {
        let e = guarded::prepare(&g, STAMP, &request(edits), &p, &|| false)
            .err()
            .unwrap();
        assert_eq!(e.code, "destructive");
    }
}

#[test]
fn removal_cannot_silently_change_other_nodes_or_groups() {
    let mut g = sample();
    let mut p = policy(&[0]);
    p.allow_remove = true;
    p.require_successful_evaluation = false;
    let r = request(r#"[{"op":"remove","node":"0"}]"#);
    assert_eq!(
        guarded::prepare(&g, STAMP, &r, &p, &|| false)
            .err()
            .unwrap()
            .code,
        "scope"
    );
    p.writable_existing.insert(2);
    nodes::annotations::add_group(&mut g, &[0, 1], "protected").unwrap();
    assert_eq!(
        guarded::prepare(&g, STAMP, &r, &p, &|| false)
            .err()
            .unwrap()
            .code,
        "protected_reference"
    );
}

#[test]
fn stale_revision_session_permission_and_signed_zero_reject() {
    let mut g = sample();
    g.node_mut(0).unwrap().params.insert("value".into(), 0.);
    let p = policy(&[0, 2]);
    let r = request(r#"[{"op":"set","node":"0","input":"value","value":9}]"#);
    for stamp in [
        Stamp {
            revision: 43,
            ..STAMP
        },
        Stamp {
            session: 8,
            ..STAMP
        },
    ] {
        let prepared = guarded::prepare(&g, STAMP, &r, &p, &|| false).unwrap();
        let before = snapshot(&g);
        assert!(prepared.commit(&mut g, stamp, &p, &|| false).is_err());
        assert_eq!(snapshot(&g), before);
    }
    let prepared = guarded::prepare(&g, STAMP, &r, &p, &|| false).unwrap();
    assert!(
        prepared
            .commit(&mut g, STAMP, &Policy::default(), &|| false)
            .is_err()
    );
    let prepared = guarded::prepare(&g, STAMP, &r, &p, &|| false).unwrap();
    g.node_mut(0).unwrap().params.insert("value".into(), -0.);
    let before = snapshot(&g);
    assert!(prepared.commit(&mut g, STAMP, &p, &|| false).is_err());
    assert_eq!(snapshot(&g), before);
}

#[test]
fn invalid_types_cycles_aliases_and_limits_are_atomic() {
    let g = sample();
    let mut p = policy(&[0, 1, 2]);
    p.max_new_nodes = 2;
    p.allow_replace_wire = true;
    let before = snapshot(&g);
    for edits in [
        r#"[{"op":"set","node":"0","input":"value","value":8},{"op":"connect","from":"2","to":"2","input":"a"}]"#,
        r#"[{"op":"add","alias":"p","kind":"point","position":[0,0]},{"op":"connect","from":"p","to":"2","input":"a"}]"#,
        r#"[{"op":"add","alias":"x","kind":"number","position":[0,0]},{"op":"add","alias":"x","kind":"number","position":[0,0]}]"#,
        r#"[{"op":"set","node":"0","input":"value","value":1e99}]"#,
        r#"[{"op":"add","alias":"s","kind":"script","position":[0,0]}]"#,
        r#"[{"op":"move","node":"0","position":[1000001,0]}]"#,
    ] {
        assert!(guarded::prepare(&g, STAMP, &request(edits), &p, &|| false).is_err());
        assert_eq!(snapshot(&g), before);
    }
    p.max_edits = 0;
    let r = request(r#"[{"op":"move","node":"0","position":[0,0]}]"#);
    assert!(guarded::prepare(&g, STAMP, &r, &p, &|| false).is_err());
}

#[test]
fn cancellation_does_not_commit() {
    let mut g = sample();
    let p = policy(&[0, 2]);
    let r = request(r#"[{"op":"set","node":"0","input":"value","value":9}]"#);
    let before = snapshot(&g);
    assert!(guarded::prepare(&g, STAMP, &r, &p, &|| true).is_err());
    let prepared = guarded::prepare(&g, STAMP, &r, &p, &|| false).unwrap();
    assert!(prepared.commit(&mut g, STAMP, &p, &|| true).is_err());
    assert_eq!(snapshot(&g), before);
}

#[test]
fn evaluation_failure_blocks_approval_but_inspection_reports_it() {
    let mut g = sample();
    let id = g.add(NodeKind::Divide, [0., 0.]).unwrap();
    g.node_mut(id).unwrap().params.insert("b".into(), 0.);
    let p = policy(&[id]);
    let r = request("[]");
    assert_eq!(
        guarded::prepare(&g, STAMP, &r, &p, &|| false)
            .err()
            .unwrap()
            .code,
        "evaluation_failed"
    );
    let page = guarded::inspect(&g, STAMP, 0, 32, true, &|| false).unwrap();
    let node = page.nodes.iter().find(|n| n.id == id.to_string()).unwrap();
    assert_eq!(node.status, "error");
    assert!(node.error.is_some());
    assert!(page.diagnostics.unwrap().failed_count > 0);
}

#[test]
fn inspection_is_paged_and_ids_are_lossless() {
    let mut g = sample();
    g.next_id = 9_007_199_254_740_993;
    let id = g.add(NodeKind::Number, [0., 0.]).unwrap();
    let page = guarded::inspect(&g, STAMP, 0, 2, false, &|| false).unwrap();
    assert_eq!(page.next_offset, Some(2));
    assert_eq!(page.nodes[0].downstream, vec!["2"]);
    assert_eq!(page.nodes[0].status, "unevaluated");
    assert!(page.diagnostics.is_none());
    let page = guarded::inspect(&g, STAMP, 2, 2, true, &|| false).unwrap();
    assert_eq!(page.next_offset, None);
    assert_eq!(page.nodes[0].stats.as_ref().unwrap().kinds["number"], 1);
    assert_eq!(page.nodes[1].id, id.to_string());
    let json = serde_json::to_value(page).unwrap();
    assert_eq!(json["nodes"][1]["id"], id.to_string());
    assert!(guarded::inspect(&g, STAMP, 0, 0, false, &|| false).is_err());
    assert!(guarded::inspect(&g, STAMP, 0, 33, false, &|| false).is_err());
    assert!(guarded::inspect(&g, STAMP, usize::MAX, 1, false, &|| false).is_err());
}
