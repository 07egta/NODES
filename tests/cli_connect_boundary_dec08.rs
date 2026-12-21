//! Real external-process contract for the existing primary-output Graph API v1.
//! No PortId, multi-output, GUI, MCP, or graph implementation changes.
use nodes::persistence;
use serde_json::{Value as Json, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sequence = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "nodes-connect-boundary-{}-{stamp}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn request(&self, edits: Vec<Json>) -> PathBuf {
        let path = self.path("接続 request.json");
        fs::write(
            &path,
            serde_json::to_vec(&json!({"api_version": 1, "edits": edits})).unwrap(),
        )
        .unwrap();
        path
    }

    fn baseline(&self) -> PathBuf {
        let request = self.request(vec![
            json!({"op":"add","alias":"left","kind":"number","position":[0,0]}),
            json!({"op":"add","alias":"right","kind":"number","position":[0,100]}),
            json!({"op":"add","alias":"a","kind":"add","position":[200,0]}),
            json!({"op":"add","alias":"b","kind":"add","position":[400,0]}),
            json!({"op":"add","alias":"c","kind":"add","position":[600,0]}),
            json!({"op":"add","alias":"point","kind":"point","position":[0,200]}),
            json!({"op":"set","node":"left","input":"value","value":7}),
            json!({"op":"set","node":"right","input":"value","value":5}),
            connect("left", "a", "a"),
            connect("right", "a", "b"),
            connect("a", "b", "a"),
            connect("right", "b", "b"),
            connect("b", "c", "a"),
            connect("left", "c", "b"),
        ]);
        let source = self.path("元の作品.morph");
        let report = cli("build", &[&request, &source], 0);
        assert_values(&report, [12.0, 17.0, 24.0]);
        assert_wires(&source, 0);
        source
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn connect(from: &str, to: &str, input: &str) -> Json {
    json!({"op":"connect","from":from,"to":to,"input":input})
}

fn cli(command: &str, paths: &[&Path], code: i32) -> Json {
    let output = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg(command)
        .args(paths)
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "{command}: {error}; stdout={}; stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    assert_eq!(output.status.code(), Some(code), "{command}: {report}");
    assert_eq!(report["command"], command);
    assert_eq!(report["cli_version"], 1);
    assert_eq!(report["api_version"], 1);
    assert_eq!(report["ok"], code == 0);
    report
}

fn assert_values(report: &Json, expected: [f64; 3]) {
    let nodes = report["result"]["evaluation"]["nodes"].as_array().unwrap();
    for (id, value) in (2_u64..=4).zip(expected) {
        let node = nodes.iter().find(|node| node["node_id"] == id).unwrap();
        assert_eq!(node["data"]["preview"][0]["value"], value, "node {id}");
    }
}

fn assert_wires(path: &Path, first_source: u64) {
    let project = persistence::load(path).unwrap();
    assert_eq!(project.graph.nodes.len(), 6);
    assert_eq!(project.graph.next_id, 6);
    for (id, a, b) in [(2, first_source, 1), (3, 2, 1), (4, 3, 0)] {
        let node = project.graph.node(id).unwrap();
        assert_eq!(node.inputs.len(), 2);
        assert_eq!(node.inputs.get("a"), Some(&a));
        assert_eq!(node.inputs.get("b"), Some(&b));
    }
}

#[test]
fn cli_connect_valid_replacement_and_replay_across_requests() {
    let fixture = Fixture::new();
    let source = fixture.baseline();
    let original = fs::read(&source).unwrap();
    let destination = fixture.path("付け替え.morph");
    let request = fixture.request(vec![connect("1", "2", "a")]);

    // A single connect to an occupied input is a replacement in v1, not an
    // error. A repeated request is legal and must not accumulate a second wire.
    let report = cli("apply", &[&source, &request, &destination], 0);
    assert_values(&report, [10.0, 15.0, 22.0]);
    assert_wires(&destination, 1);
    let expected = persistence::load(&destination).unwrap();
    let report = cli("apply", &[&destination, &request, &destination], 0);
    assert_values(&report, [10.0, 15.0, 22.0]);
    assert_eq!(persistence::load(&destination).unwrap(), expected);
    assert_values(&cli("evaluate", &[&destination], 0), [10.0, 15.0, 22.0]);
    assert_eq!(fs::read(&source).unwrap(), original);
}

#[test]
fn cli_rejects_bad_connections_without_publishing_any_candidate() {
    let fixture = Fixture::new();
    let source = fixture.baseline();
    let original = fs::read(&source).unwrap();
    let destination = fixture.path("既存の別作品.morph");
    let missing = fixture.path("存在しない作品.morph");
    let request = fixture.request(vec![connect("1", "2", "a")]);
    cli("apply", &[&source, &request, &destination], 0);
    let previous_destination = fs::read(&destination).unwrap();
    assert_ne!(original, previous_destination);

    let cases = [
        (
            "unknown input",
            "入力が見つかりません",
            vec![connect("0", "2", "not_a_port")],
        ),
        (
            "wrong type (Point to Number)",
            "接続できません",
            vec![connect("5", "2", "a")],
        ),
        (
            "duplicate same source",
            "duplicate input connection edit",
            vec![connect("1", "2", "a"), connect("1", "2", "a")],
        ),
        (
            "duplicate different source",
            "duplicate input connection edit",
            vec![connect("1", "2", "a"), connect("0", "2", "a")],
        ),
        ("self cycle", "循環", vec![connect("2", "2", "a")]),
        (
            "transitive cycle C to A",
            "循環",
            vec![connect("4", "2", "a")],
        ),
        (
            "unknown source",
            "unknown source alias",
            vec![connect("999", "2", "a")],
        ),
        (
            "unknown target",
            "unknown target alias",
            vec![connect("0", "999", "a")],
        ),
    ];
    for (label, message, bad) in cases {
        // This first valid edit changes C.b from 0 to 1. None of that
        // candidate may reach disk even when a later connect is rejected.
        let mut edits = vec![connect("1", "4", "b")];
        edits.extend(bad);
        let request = fixture.request(edits);
        for target in [&source, &destination, &missing] {
            let report = cli("apply", &[&source, &request, target], 1);
            assert_eq!(report["error"]["code"], "apply_failed", "{label}: {report}");
            assert!(
                report["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains(message),
                "{label}: {report}"
            );
            assert_eq!(report["error"]["nodes"], json!([]), "{label}: {report}");
            assert_eq!(fs::read(&source).unwrap(), original, "{label}");
            assert_eq!(
                fs::read(&destination).unwrap(),
                previous_destination,
                "{label}"
            );
            assert!(!missing.exists(), "{label}");
        }
    }

    // V1 exposes no named source-port selector. Unknown output fields must
    // fail at parsing, not silently fall back to the primary output.
    let request = fixture.request(vec![
        json!({"op":"connect","from":"0","to":"2","input":"a","output":"no_such_port"}),
    ]);
    let report = cli("apply", &[&source, &request, &destination], 1);
    assert_eq!(report["error"]["code"], "invalid_request");
    assert!(
        report["error"]["message"]
            .as_str()
            .unwrap()
            .contains("output")
    );
    assert_eq!(fs::read(&source).unwrap(), original);
    assert_eq!(fs::read(&destination).unwrap(), previous_destination);
    assert!(!missing.exists());

    // Verify that the original and distinct destination remain evaluable.
    assert_wires(&source, 0);
    assert_wires(&destination, 1);
    assert_values(&cli("evaluate", &[&source], 0), [12.0, 17.0, 24.0]);
    assert_values(&cli("evaluate", &[&destination], 0), [10.0, 15.0, 22.0]);
}
