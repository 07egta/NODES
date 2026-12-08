//! Creation-only external API contract, using the real console and GUI's graph
//! creation primitive. No desktop event loop or MCP transport is exercised.
use nodes::graph_api;
use nodes::model::{Graph, NodeKind};
use nodes::persistence::{self, Project};
use serde_json::{Value as Json, json};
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
fn cli_apply_creation_matches_plain_gui_graph_add_with_sparse_existing_ids() {
    let scratch = Scratch::new();
    let source = scratch.path("元の作品.morph");
    let request = scratch.path("creation.json");
    let destination = scratch.path("作成結果.morph");

    let mut graph = Graph::default();
    let existing = graph.add(NodeKind::Number, [12.0, -8.0]).unwrap();
    let removed = graph.add(NodeKind::Number, [0.0, 0.0]).unwrap();
    graph.remove(removed);
    let node = graph.node_mut(existing).unwrap();
    node.name = "既存ノード".into();
    node.params.insert("value".into(), 27.0);
    node.preview = false;
    assert_eq!(existing, 0);
    assert_eq!(graph.next_id, 2);
    let mut original = Project::new("作成境界", graph);
    original.pan = [44.0, -28.0];
    original.zoom = 1.25;
    persistence::save(&source, &original).unwrap();
    let source_bytes = fs::read(&source).unwrap();

    // Literal wire-format kinds and coordinates: no serializer of Edit or
    // NodeKind is used to manufacture the external request.
    fs::write(
        &request,
        br#"{"api_version":1,"edits":[
            {"op":"add","alias":"first","kind":"number","position":[-125.5,64.25]},
            {"op":"add","alias":"sum","kind":"add","position":[0,-32]},
            {"op":"add","alias":"point","kind":"point","position":[140,12.5]},
            {"op":"add","alias":"circle","kind":"circle","position":[280,-48]},
            {"op":"add","alias":"box","kind":"box","position":[420,72]},
            {"op":"add","alias":"second","kind":"number","position":[-125.5,64.25]}
        ]}"#,
    )
    .unwrap();

    let (output, report) = invoke("apply", &[&source, &request, &destination]);
    assert!(output.status.success(), "{report}");
    assert_eq!(report["ok"], true);
    assert_eq!(report["api_version"], 1);
    assert_eq!(report["command"], "apply");
    assert_eq!(
        report["result"]["node_ids"],
        json!({"0":0,"first":2,"sum":3,"point":4,"circle":5,"box":6,"second":7})
    );
    let actual = persistence::load(&destination).unwrap();

    // NodesApp::add_node_at uses Graph::add(kind, at) for a plain placement.
    // Compare the complete model with that route at identical canvas positions,
    // not with a second Graph API request or with an API-derived default oracle.
    let cases = [
        (
            NodeKind::Number,
            [-125.5, 64.25],
            "数値",
            json!({"value":1.0}),
        ),
        (
            NodeKind::Add,
            [0.0, -32.0],
            "足し算",
            json!({"a":0.0,"b":10.0}),
        ),
        (
            NodeKind::Point,
            [140.0, 12.5],
            "点",
            json!({"x":0.0,"y":0.0,"z":0.0}),
        ),
        (
            NodeKind::Circle,
            [280.0, -48.0],
            "円",
            json!({"radius":30.0,"segments":64.0}),
        ),
        (
            NodeKind::Box,
            [420.0, 72.0],
            "箱",
            json!({"width":40.0,"depth":40.0,"height":40.0}),
        ),
        (
            NodeKind::Number,
            [-125.5, 64.25],
            "数値",
            json!({"value":1.0}),
        ),
    ];
    let mut gui_model = original;
    for (offset, (kind, position, label, defaults)) in cases.into_iter().enumerate() {
        let id = gui_model.graph.add(kind, position).unwrap();
        assert_eq!(id, offset as u64 + 2);
        let node = actual.graph.node(id).unwrap();
        assert_eq!(node.kind, kind);
        assert_eq!(node.position, position);
        assert_eq!(node.name, label);
        assert_eq!(serde_json::to_value(&node.params).unwrap(), defaults);
        assert!(node.inputs.is_empty());
        assert!(node.preview);
    }
    assert_eq!(actual.graph.next_id, 8);
    assert!(actual.graph.node(1).is_none());
    assert_eq!(actual, gui_model);
    assert_eq!(fs::read(&source).unwrap(), source_bytes);
}

#[test]
fn api_add_reroute_keeps_empty_defaults_and_nonpreview_gui_model() {
    // A creation-only boundary test for a node whose unconnected evaluation
    // need not succeed. Unlike CLI apply, Graph API apply does not evaluate.
    let mut api_model = Graph::default();
    let request = graph_api::parse_request(
        br#"{"api_version":1,"edits":[
            {"op":"add","alias":"relay","kind":"reroute","position":[-1000000,1000000]}
        ]}"#,
    )
    .unwrap();
    let aliases = graph_api::apply(&mut api_model, &request).unwrap();
    assert_eq!(aliases.len(), 1);
    assert_eq!(aliases.get("relay"), Some(&0));

    let mut gui_model = Graph::default();
    let id = gui_model
        .add(NodeKind::Reroute, [-1_000_000.0, 1_000_000.0])
        .unwrap();
    assert_eq!(id, 0);
    let node = api_model.node(id).unwrap();
    assert_eq!(node.position, [-1_000_000.0, 1_000_000.0]);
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
    fs::write(&destination, &before).unwrap();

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
    assert_unknown_kind("apply", &[&source, &request, &destination]);
    assert_unknown_kind("apply", &[&source, &request, &absent]);
    assert_unknown_kind("apply", &[&source, &request, &source]);
    assert_unknown_kind("build", &[&request, &destination]);
    assert_unknown_kind("build", &[&request, &absent]);
    assert_eq!(fs::read(&source).unwrap(), before);
    assert_eq!(fs::read(&destination).unwrap(), before);
    assert!(!absent.exists());
}
