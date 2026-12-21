//! Distinguish an edit transaction from evaluation and from separate CLI calls.
use nodes::graph_api::{self, Request};
use nodes::model::{Graph, Value};
use nodes::persistence;
use serde_json::{Value as Json, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const BASE: &[u8] = include_bytes!("../examples/interop/ai-add.json");
static NEXT: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let seq = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nodes-ai-publication-{}-{stamp}-{seq}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn request(edits: &[Json]) -> Request {
    let bytes = serde_json::to_vec(&json!({"api_version": 1, "edits": edits})).unwrap();
    graph_api::parse_request(&bytes).unwrap()
}

fn number(graph: &Graph, id: u64) -> f64 {
    let result = graph_api::evaluate(graph, &|| false).unwrap();
    assert!(!result.cancelled);
    let tree = result.outputs[&id].as_ref().unwrap();
    assert_eq!(tree.item_count(), 1);
    match tree.branches.values().flatten().next().unwrap() {
        Value::Number(value) => *value,
        other => panic!("expected number, got {other:?}"),
    }
}

fn evaluation_failure_edits() -> Vec<Json> {
    vec![
        json!({"op":"set", "node":"0", "input":"value", "value":13}),
        json!({"op":"add", "alias":"quotient", "kind":"divide", "position":[10,20]}),
        json!({"op":"set", "node":"quotient", "input":"a", "value":8}),
        json!({"op":"set", "node":"quotient", "input":"b", "value":0}),
    ]
}

#[test]
fn separate_requests_keep_prior_success_but_a_failed_batch_keeps_no_prefix() {
    let mut graph = graph_api::build(&graph_api::parse_request(BASE).unwrap())
        .unwrap()
        .graph;
    graph_api::apply(
        &mut graph,
        &request(&[json!({"op":"set", "node":"0", "input":"value", "value":11})]),
    )
    .unwrap();
    assert_eq!(number(&graph, 2), 16.0);
    let committed = graph.clone();
    let prefix = vec![
        json!({"op":"remove", "node":"1"}),
        json!({"op":"move", "node":"0", "position":[123,-50]}),
        json!({"op":"add", "alias":"candidate", "kind":"number", "position":[0,0]}),
    ];
    // Positive control: prove the prefix itself really performs valid edits.
    let mut control = committed.clone();
    let expected = graph_api::apply(&mut control, &request(&prefix)).unwrap();
    assert_ne!(control, committed);
    assert!(control.node(1).is_none());
    assert!(control.node(expected["candidate"]).is_some());

    let mut rejected = prefix.clone();
    rejected.push(json!({"op":"move", "node":"absent", "position":[0,0]}));
    let error = graph_api::apply(&mut graph, &request(&rejected)).unwrap_err();
    assert_eq!(error, "unknown node alias");
    assert_eq!(graph, committed);
    assert_eq!(graph.next_id, committed.next_id);
    assert_eq!(number(&graph, 2), 16.0);

    // Retrying the valid prefix must allocate the same ID as the control.
    let actual = graph_api::apply(&mut graph, &request(&prefix)).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(graph, control);
}

fn cli_apply(source: &Path, edit: &Path, destination: &Path, error: Option<&str>) -> Json {
    let output = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg("apply")
        .args([source, edit, destination])
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "invalid CLI JSON: {e}; stdout={}; stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    assert_eq!(output.status.code(), Some(i32::from(error.is_some())));
    assert_eq!(report["ok"], error.is_none());
    assert_eq!(report["cli_version"], 1);
    assert_eq!(report["api_version"], 1);
    if let Some(code) = error {
        assert_eq!(report["error"]["code"], code);
        assert!(report.get("result").is_none());
    }
    report
}

#[test]
fn evaluation_failure_is_after_graph_edit_but_before_cli_publication() {
    let temp = Temp::new();
    let source = temp.0.join("original.morph");
    let destination = temp.0.join("existing.morph");
    let missing = temp.0.join("not-created.morph");
    let edit = temp.0.join("edit.json");
    let mut project = graph_api::build(&graph_api::parse_request(BASE).unwrap()).unwrap();
    project.name = "作品の保持".into();
    persistence::save(&source, &project).unwrap();
    fs::copy(&source, &destination).unwrap();
    let original_bytes = fs::read(&source).unwrap();
    fs::write(
        &edit,
        br#"{"api_version":1,"edits":[{"op":"set","node":"0","input":"value","value":11}]}"#,
    )
    .unwrap();
    cli_apply(&source, &edit, &source, None);
    let committed_bytes = fs::read(&source).unwrap();
    assert_ne!(committed_bytes, original_bytes);
    let committed = persistence::load(&source).unwrap();
    assert_eq!(committed.name, project.name);
    assert_eq!(number(&committed.graph, 2), 16.0);

    let mut edits = evaluation_failure_edits();
    let mut candidate = committed.graph.clone();
    let ids = graph_api::apply(&mut candidate, &request(&edits)).unwrap();
    let quotient = ids["quotient"];
    let applied = candidate.clone();
    let evaluated = graph_api::evaluate(&candidate, &|| false).unwrap();
    assert!(!evaluated.cancelled);
    assert!(evaluated.outputs[&quotient].is_err());
    assert_eq!(number(&candidate, 2), 18.0);
    assert_eq!(candidate, applied);
    assert_ne!(candidate, committed.graph);

    let bad_bytes = serde_json::to_vec(&json!({"api_version":1, "edits":edits})).unwrap();
    fs::write(&edit, &bad_bytes).unwrap();
    for target in [&source, &destination, &missing] {
        let report = cli_apply(&source, &edit, target, Some("evaluation_failed"));
        assert!(
            report["error"]["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|node| node["node_id"] == quotient)
        );
        assert_eq!(fs::read(&source).unwrap(), committed_bytes);
        assert_eq!(fs::read(&destination).unwrap(), original_bytes);
        assert!(!missing.exists());
        assert_eq!(fs::read(&edit).unwrap(), bad_bytes);
        assert_eq!(persistence::load(&source).unwrap(), committed);
    }

    // Repair the same request and retry, rather than manually undoing anything.
    edits[3]["value"] = json!(2);
    fs::write(
        &edit,
        serde_json::to_vec(&json!({"api_version":1, "edits":edits})).unwrap(),
    )
    .unwrap();
    let report = cli_apply(&source, &edit, &missing, None);
    assert_eq!(report["result"]["node_ids"]["quotient"], quotient);
    let repaired = persistence::load(&missing).unwrap();
    assert_eq!(repaired.name, committed.name);
    assert_eq!(number(&repaired.graph, 2), 18.0);
    assert_eq!(number(&repaired.graph, quotient), 4.0);
    assert_eq!(fs::read(&source).unwrap(), committed_bytes);
    assert_eq!(fs::read(&destination).unwrap(), original_bytes);
}
