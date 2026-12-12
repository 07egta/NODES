//! External node creation contract at the real CLI and GUI's Graph::add boundary.
use nodes::model::{Graph, NodeKind};
use nodes::persistence::{self, Project};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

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
            "nodes-create-contract-{}-{stamp}-{seq}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn apply(source: &Path, request: &Path, destination: &Path, code: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg("apply")
        .args([source, request, destination])
        .output()
        .unwrap();
    let response: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "invalid JSON: {error}; stdout={}; stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    assert_eq!(output.status.code(), Some(code), "{response}");
    assert_eq!(response["api_version"], 1);
    assert_eq!(response["command"], "apply");
    assert_eq!(response["ok"], code == 0);
    response
}

fn seed(source: &Path) -> Project {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [15., 25.]).unwrap();
    let removed = graph.add(NodeKind::Number, [30., 40.]).unwrap();
    let add = graph.add(NodeKind::Add, [300., 25.]).unwrap();
    graph.remove(removed);
    graph.node_mut(number).unwrap().name = "既存の値".into();
    graph
        .node_mut(number)
        .unwrap()
        .params
        .insert("value".into(), 7.25);
    graph.connect(number, add, "a").unwrap();
    assert_eq!(graph.next_id, 3);
    let project = Project::new("外部ノード作成", graph);
    persistence::save(source, &project).unwrap();
    persistence::load(source).unwrap()
}

struct Case {
    alias: &'static str,
    wire_kind: &'static str,
    kind: NodeKind,
    id: u64,
    position: [f32; 2],
    name: &'static str,
    params: &'static [(&'static str, f64)],
}

// Literal expectations from the existing v1 model specification, independent
// of catalog serialization and of the GUI's shared constructor.
const CASES: [Case; 5] = [
    Case {
        alias: "number",
        wire_kind: "number",
        kind: NodeKind::Number,
        id: 3,
        position: [123.5, -45.25],
        name: "数値",
        params: &[("value", 1.)],
    },
    Case {
        alias: "sum",
        wire_kind: "add",
        kind: NodeKind::Add,
        id: 4,
        position: [-1000000., 1000000.],
        name: "足し算",
        params: &[("a", 0.), ("b", 10.)],
    },
    Case {
        alias: "point",
        wire_kind: "point",
        kind: NodeKind::Point,
        id: 5,
        position: [-17.5, 8.25],
        name: "点",
        params: &[("x", 0.), ("y", 0.), ("z", 0.)],
    },
    Case {
        alias: "circle",
        wire_kind: "circle",
        kind: NodeKind::Circle,
        id: 6,
        position: [320., 240.],
        name: "円",
        params: &[("radius", 30.), ("segments", 64.)],
    },
    Case {
        alias: "second_number",
        wire_kind: "number",
        kind: NodeKind::Number,
        id: 7,
        position: [123.5, -45.25],
        name: "数値",
        params: &[("value", 1.)],
    },
];

#[test]
fn external_add_receipts_and_saved_nodes_match_direct_gui_placement() {
    let temp = Temp::new();
    let source = temp.path("既存.morph");
    let destination = temp.path("作成結果.morph");
    let request = temp.path("add.json");
    let before = seed(&source);
    let original = fs::read(&source).unwrap();

    let edits: Vec<_> = CASES
        .iter()
        .map(|case| {
            json!({
                "op": "add",
                "alias": case.alias,
                "kind": case.wire_kind,
                "position": case.position,
            })
        })
        .collect();
    let bytes = serde_json::to_vec(&json!({"api_version": 1, "edits": edits})).unwrap();
    fs::write(&request, &bytes).unwrap();
    let receipt = apply(&source, &request, &destination, 0);
    assert_eq!(
        receipt["result"]["node_ids"],
        json!({"0": 0, "2": 2, "number": 3, "sum": 4, "point": 5, "circle": 6,
               "second_number": 7})
    );
    let actual = persistence::load(&destination).unwrap();

    // NodesApp::add_node_at uses this same Graph::add path for placement
    // without automatic wiring. This is not an egui event replay.
    let mut native = before;
    for case in &CASES {
        let id = native.graph.add(case.kind, case.position).unwrap();
        assert_eq!(id, case.id);
        let node = actual.graph.node(case.id).unwrap();
        let params: BTreeMap<String, f64> = case
            .params
            .iter()
            .map(|&(key, value)| (key.to_owned(), value))
            .collect();
        assert_eq!(node.id, case.id);
        assert_eq!(node.kind, case.kind);
        assert_eq!(node.position, case.position);
        assert_eq!(node.name, case.name);
        assert_eq!(node.params, params);
        assert!(node.inputs.is_empty());
        assert!(node.preview);
    }
    assert!(actual.graph.node(1).is_none());
    assert_eq!(actual.graph.next_id, 8);
    assert_eq!(actual, native);
    assert_eq!(fs::read(&source).unwrap(), original);
    assert_eq!(fs::read(&request).unwrap(), bytes);
}

#[test]
fn unknown_type_is_a_parse_error_not_a_known_but_forbidden_kind() {
    let temp = Temp::new();
    let source = temp.path("source.morph");
    let destination = temp.path("result.morph");
    let request = temp.path("invalid.json");
    seed(&source);
    let original = fs::read(&source).unwrap();

    for (kind, expected) in [
        ("nodes_fixture_no_such_kind", "invalid_request"),
        ("script", "apply_failed"),
    ] {
        let bytes = serde_json::to_vec(&json!({
            "api_version": 1,
            "edits": [{"op": "add", "alias": "new", "kind": kind, "position": [0, 0]}]
        }))
        .unwrap();
        fs::write(&request, &bytes).unwrap();
        let response = apply(&source, &request, &destination, 1);
        assert_eq!(response["error"]["code"], expected);
        assert!(
            response["error"]["message"]
                .as_str()
                .is_some_and(|message| !message.is_empty())
        );
        assert!(response.get("result").is_none());
        assert!(!destination.exists());
        assert_eq!(fs::read(&source).unwrap(), original);
        assert_eq!(fs::read(&request).unwrap(), bytes);
    }
}

#[test]
fn out_of_canvas_position_is_refused_without_an_allocated_node_id() {
    let temp = Temp::new();
    let source = temp.path("source.morph");
    let destination = temp.path("result.morph");
    let request = temp.path("position.json");
    let project = seed(&source);
    let original = fs::read(&source).unwrap();
    for position in [[1000001., 0.], [0., -1000001.]] {
        let mut native = project.graph.clone();
        assert!(native.add(NodeKind::Number, position).is_err());
        assert_eq!(native, project.graph);
        fs::write(
            &request,
            serde_json::to_vec(&json!({
                "api_version": 1,
                "edits": [{"op": "add", "alias": "new", "kind": "number", "position": position}]
            }))
            .unwrap(),
        )
        .unwrap();
        let response = apply(&source, &request, &destination, 1);
        assert_eq!(response["error"]["code"], "apply_failed");
        assert!(response.get("result").is_none());
        assert!(!destination.exists());
        assert_eq!(fs::read(&source).unwrap(), original);
    }
}
