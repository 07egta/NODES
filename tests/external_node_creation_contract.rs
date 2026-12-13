//! Supplement to the representative CLI creation fixture in PR #1732.
//! Exercise creation without numeric defaults and mixed-request rejection.
//! No desktop event loop or MCP transport is exercised.
use nodes::graph_api;
use nodes::model::{Graph, NodeKind};
use nodes::persistence::{self, Project};
use serde_json::Value as Json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sequence = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nodes-creation-contract-{}-{stamp}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn invoke(command: &str, paths: &[&Path]) -> (Output, Json) {
    let output = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg(command)
        .args(paths)
        .output()
        .unwrap();
    let report = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "{command}: invalid JSON: {error}; stdout={}; stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    (output, report)
}

#[test]
fn api_add_reroute_keeps_empty_defaults_and_nonpreview_gui_model() {
    // A creation-only boundary test for a node whose unconnected evaluation
    // need not succeed. Unlike CLI apply, Graph API apply does not evaluate.
    let mut api_model = Graph::default();
    let request = graph_api::parse_request(
        br#"{"api_version":1,"edits":[
            {"op":"add","alias":"relay","kind":"reroute","position":[-42.25,16.5]}
        ]}"#,
    )
    .unwrap();
    let aliases = graph_api::apply(&mut api_model, &request).unwrap();
    assert_eq!(aliases.len(), 1);
    assert_eq!(aliases.get("relay"), Some(&0));

    let mut gui_model = Graph::default();
    let id = gui_model.add(NodeKind::Reroute, [-42.25, 16.5]).unwrap();
    assert_eq!(id, 0);
    let node = api_model.node(id).unwrap();
    assert_eq!(node.position, [-42.25, 16.5]);
    assert_eq!(node.name, "リルート点");
    assert!(node.params.is_empty());
    assert!(node.inputs.is_empty());
    assert!(!node.preview);
    assert_eq!(api_model, gui_model);
}

fn assert_unknown_kind(command: &str, paths: &[&Path]) {
    let (output, report) = invoke(command, paths);
    assert_eq!(output.status.code(), Some(1), "{report}");
    assert_eq!(report["ok"], false);
    assert_eq!(report["api_version"], 1);
    assert_eq!(report["command"], command);
    assert_eq!(report["error"]["code"], "invalid_request");
    assert!(
        report["error"]["message"]
            .as_str()
            .unwrap()
            .contains("nodes_unknown_fixture_kind"),
        "{report}"
    );
    assert!(report.get("result").is_none());
}

#[test]
fn unknown_node_kind_rejects_whole_request_before_creating_or_saving() {
    let scratch = Scratch::new();
    let source = scratch.path("original.morph");
    let request = scratch.path("unknown.json");
    let destination = scratch.path("existing.morph");
    let absent = scratch.path("must-not-exist.morph");
    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [3.0, 4.0]).unwrap();
    persistence::save(&source, &Project::new("unchanged", graph)).unwrap();
    let before = fs::read(&source).unwrap();
    let destination_before = b"existing destination must not change";
    fs::write(&destination, destination_before).unwrap();

    // The first edit is valid. The second is not an enum variant (distinct
    // from a recognized but capability-blocked kind such as Script).
    fs::write(
        &request,
        br#"{"api_version":1,"edits":[
            {"op":"add","alias":"valid_prefix","kind":"number","position":[10,20]},
            {"op":"add","alias":"unknown","kind":"nodes_unknown_fixture_kind","position":[30,40]}
        ]}"#,
    )
    .unwrap();
    let request_before = fs::read(&request).unwrap();
    assert_unknown_kind("apply", &[&source, &request, &destination]);
    assert_eq!(fs::read(&destination).unwrap(), destination_before);
    assert_unknown_kind("apply", &[&source, &request, &source]);
    assert_eq!(fs::read(&source).unwrap(), before);
    assert_unknown_kind("build", &[&request, &destination]);
    assert_unknown_kind("build", &[&request, &absent]);
    assert_eq!(fs::read(&source).unwrap(), before);
    assert_eq!(fs::read(&destination).unwrap(), destination_before);
    assert_eq!(fs::read(&request).unwrap(), request_before);
    assert!(!absent.exists());
}
