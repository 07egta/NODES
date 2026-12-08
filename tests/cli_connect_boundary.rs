//! External-process acceptance of the legacy v1 connection transaction.
//! Unlike the Rust API and tagged-port fixtures, these assertions observe the
//! CLI response, persisted graph, evaluation preview and destination bytes.
use nodes::persistence;
use serde_json::{Value as Json, json};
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
            "nodes-connect-{}-{stamp}-{seq}",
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

fn cli(command: &str, paths: &[&Path], code: i32) -> Json {
    let output = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg(command)
        .args(paths)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(code),
        "{command}: stdout={}; stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Json = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["cli_version"], 1);
    assert_eq!(report["api_version"], 1);
    assert_eq!(report["ok"], code == 0);
    report
}

fn wire(from: &str, to: &str, input: &str) -> Json {
    json!({"op":"connect", "from":from, "to":to, "input":input})
}

fn write_request(path: &Path, edits: &[Json]) -> Vec<u8> {
    let bytes = serde_json::to_vec(&json!({"api_version":1, "edits":edits})).unwrap();
    fs::write(path, &bytes).unwrap();
    bytes
}

fn number_preview(report: &Json, id: u64) -> &Json {
    &report["result"]["evaluation"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["node_id"] == id)
        .unwrap()["data"]["preview"][0]["value"]
}

// Native IDs are deterministic in a newly built project: 0 and 1 are
// Number, 2 is Point, 3 and 4 are Add. Initial outputs: 7+3=10, 10+2=12.
fn baseline(temp: &Temp) -> PathBuf {
    let request = temp.path("build.json");
    let source = temp.path("source.morph");
    let edits = [
        json!({"op":"add","alias":"left","kind":"number","position":[0,0]}),
        json!({"op":"set","node":"left","input":"value","value":7}),
        json!({"op":"add","alias":"right","kind":"number","position":[0,100]}),
        json!({"op":"set","node":"right","input":"value","value":11}),
        json!({"op":"add","alias":"point","kind":"point","position":[0,200]}),
        json!({"op":"add","alias":"sum","kind":"add","position":[200,0]}),
        json!({"op":"set","node":"sum","input":"b","value":3}),
        json!({"op":"add","alias":"downstream","kind":"add","position":[400,0]}),
        json!({"op":"set","node":"downstream","input":"b","value":2}),
        wire("left", "sum", "a"),
        wire("sum", "downstream", "a"),
    ];
    write_request(&request, &edits);
    let built = cli("build", &[&request, &source], 0);
    assert_eq!(number_preview(&built, 3), 10.0);
    assert_eq!(number_preview(&built, 4), 12.0);
    let project = persistence::load(&source).unwrap();
    assert_eq!(project.graph.nodes.len(), 5);
    assert_eq!(project.graph.node(3).unwrap().inputs.get("a"), Some(&0));
    assert_eq!(project.graph.node(4).unwrap().inputs.get("a"), Some(&3));
    source
}

#[test]
fn existing_cli_rewire_fanout_and_replay_preserve_v1_connection_semantics() {
    let temp = Temp::new();
    let source = baseline(&temp);
    let request = temp.path("edit.json");
    let destination = temp.path("updated.morph");
    let before = fs::read(&source).unwrap();
    let mut expected = persistence::load(&source).unwrap();

    // Replace the old source of sum.a, and connect the same new source to
    // a DIFFERENT input. Per-target duplicate rejection must not ban fanout.
    let request_bytes = write_request(
        &request,
        &[wire("1", "3", "a"), wire("1", "4", "b")],
    );
    let applied = cli("apply", &[&source, &request, &destination], 0);
    assert_eq!(number_preview(&applied, 3), 14.0);
    assert_eq!(number_preview(&applied, 4), 25.0);
    expected
        .graph
        .node_mut(3)
        .unwrap()
        .inputs
        .insert("a".into(), 1);
    expected
        .graph
        .node_mut(4)
        .unwrap()
        .inputs
        .insert("b".into(), 1);
    assert_eq!(persistence::load(&destination).unwrap(), expected);
    assert_eq!(fs::read(&source).unwrap(), before);
    assert_eq!(fs::read(&request).unwrap(), request_bytes);

    // v1 documents one explicit wire edit per target per REQUEST, not a
    // blanket ban on reconnecting an existing edge in a later request.
    let replay = cli("apply", &[&destination, &request, &destination], 0);
    assert_eq!(number_preview(&replay, 4), 25.0);
    assert_eq!(persistence::load(&destination).unwrap(), expected);
}

#[test]
fn rejected_connections_preserve_in_place_and_separate_destinations() {
    let temp = Temp::new();
    let source = baseline(&temp);
    let request = temp.path("edit.json");
    let existing = temp.path("previous.morph");
    let absent = temp.path("not-created.morph");
    let before = fs::read(&source).unwrap();
    let sentinel = b"previous destination bytes";
    fs::write(&existing, sentinel).unwrap();

    let cases = [
        (
            "missing input",
            vec![wire("1", "3", "not_a_port")],
            "入力が見つかりません",
        ),
        (
            "missing source",
            vec![wire("999999", "3", "a")],
            "unknown source alias",
        ),
        (
            "missing target",
            vec![wire("1", "999999", "a")],
            "unknown target alias",
        ),
        (
            "point to number",
            vec![wire("2", "3", "a")],
            "接続できません",
        ),
        (
            "identical wire twice",
            vec![wire("1", "3", "a"), wire("1", "3", "a")],
            "duplicate input connection edit",
        ),
        (
            "two sources to one input",
            vec![wire("1", "3", "a"), wire("0", "3", "a")],
            "duplicate input connection edit",
        ),
        (
            "self cycle",
            vec![wire("3", "3", "a")],
            "循環",
        ),
        (
            "back edge across two nodes",
            vec![wire("4", "3", "a")],
            "循環",
        ),
    ];

    for (case, rejected, message) in cases {
        // These earlier legal changes must also roll back if a later
        // connection fails: value, allocated node ID, and existing wire.
        let mut edits = vec![
            json!({"op":"set","node":"0","input":"value","value":99}),
            json!({"op":"add","alias":"temporary","kind":"number","position":[0,300]}),
            wire("1", "4", "b"),
        ];
        edits.extend(rejected);
        let request_bytes = write_request(&request, &edits);
        for destination in [&source, &existing, &absent] {
            let report = cli("apply", &[&source, &request, destination], 1);
            assert_eq!(report["error"]["code"], "apply_failed", "{case}");
            assert!(
                report["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains(message),
                "{case}: {report}"
            );
            assert_eq!(fs::read(&source).unwrap(), before, "{case}");
            assert_eq!(fs::read(&existing).unwrap(), sentinel, "{case}");
            assert!(!absent.exists(), "{case}");
            assert_eq!(fs::read(&request).unwrap(), request_bytes, "{case}");
        }
    }

    // The rejected candidates must not poison the next external operation.
    let evaluated = cli("evaluate", &[&source], 0);
    assert_eq!(number_preview(&evaluated, 3), 10.0);
    assert_eq!(number_preview(&evaluated, 4), 12.0);
    write_request(&request, &[wire("1", "3", "a")]);
    let recovered = cli("apply", &[&source, &request, &source], 0);
    assert_eq!(number_preview(&recovered, 3), 14.0);
    assert_eq!(number_preview(&recovered, 4), 16.0);
}
