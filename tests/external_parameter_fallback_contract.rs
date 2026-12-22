//! External CLI readback of exact IEEE-754 parameter changes.
//! Complements #1733's ordinary parameter/type/range fixtures: this exercises
//! signed zero and a one-ULP change in a shadowed input through diff/diff-content.
//! No new getter or product code.

use serde_json::{Value as Json, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

struct Workspace(PathBuf);

impl Workspace {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = format!(
            "{stamp}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let path =
            std::env::temp_dir().join(format!("nodes-param-diff-{}-{stamp}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cli(command: &str, paths: &[&Path]) -> Json {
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
    assert!(output.status.success(), "{command}: {report}");
    assert_eq!(report["ok"], true);
    assert_eq!(report["api_version"], 1);
    assert_eq!(report["command"], command);
    report["result"].clone()
}

fn write_request(path: &Path, edits: Json) {
    fs::write(
        path,
        serde_json::to_vec(&json!({"api_version": 1, "edits": edits})).unwrap(),
    )
    .unwrap();
}

fn assert_bits(value: &Json, expected: f64) {
    assert_eq!(value.as_f64().unwrap().to_bits(), expected.to_bits());
}

fn assert_output(report: &Json, id: u64, expected: f64) {
    let node = report["evaluation"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["node_id"] == id)
        .unwrap();
    assert_eq!(node["data"]["item_count"], 1);
    assert_eq!(node["data"]["preview"][0]["kind"], "number");
    assert_bits(&node["data"]["preview"][0]["value"], expected);
}

fn assert_change(report: &Json, id: u64, field: &str, before: f64, after: f64) {
    let change = report["changes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|change| change["node_id"] == id && change["field"] == field)
        .unwrap_or_else(|| panic!("missing {id}:{field} in {report}"));
    assert_eq!(change["scope"], "node");
    assert_eq!(change["class"], "evaluation");
    assert_eq!(change["operation"], "change");
    assert_bits(&change["before"], before);
    assert_bits(&change["after"], after);
}

#[test]
fn cli_parameter_diff_preserves_signed_zero_and_one_ulp_fallback() {
    let workspace = Workspace::new();
    let request = workspace.path("edit.json");
    let source = workspace.path("source.morph");
    let edited = workspace.path("edited.morph");
    let restored = workspace.path("restored.morph");
    let next = f64::from_bits(1.0_f64.to_bits() + 1);

    write_request(
        &request,
        json!([
            {"op":"add","alias":"source","kind":"number","position":[0,0]},
            {"op":"add","alias":"sum","kind":"add","position":[200,0]},
            {"op":"set","node":"source","input":"value","value":0.0},
            {"op":"set","node":"sum","input":"a","value":1.0},
            {"op":"connect","from":"source","to":"sum","input":"a"}
        ]),
    );
    let initial = cli("build", &[&request, &source]);
    assert_output(&initial, 0, 0.0);
    assert_output(&initial, 1, 10.0);
    let source_bytes = fs::read(&source).unwrap();

    // Use raw JSON decimals to exercise the external request parser, rather
    // than constructing the Graph API's in-memory f64 values.
    fs::write(
        &request,
        br#"{"api_version":1,"edits":[
            {"op":"set","node":"0","input":"value","value":-0.0},
            {"op":"set","node":"1","input":"a","value":1.0000000000000002}
        ]}"#,
    )
    .unwrap();
    let applied = cli("apply", &[&source, &request, &edited]);
    assert_output(&applied, 0, -0.0);
    assert_output(&applied, 1, 10.0);
    let edited_bytes = fs::read(&edited).unwrap();

    // Both existing read interfaces must expose the stored exact bits, even
    // though neither change alters the downstream arithmetic result.
    for command in ["diff", "diff-content"] {
        let report = cli(command, &[&source, &edited]);
        assert_eq!(report["changed"], true);
        assert_eq!(report["change_count"], 2);
        assert_eq!(report["evaluation_performed"], false);
        assert_eq!(report["evaluation_roots"], json!([0, 1]));
        assert_eq!(report["affected_before"], json!([0, 1]));
        assert_eq!(report["affected_after"], json!([0, 1]));
        assert_change(&report, 0, "params.value", 0.0, -0.0);
        assert_change(&report, 1, "params.a", 1.0, next);

        let reverse = cli(command, &[&edited, &source]);
        assert_eq!(reverse["change_count"], 2);
        assert_change(&reverse, 0, "params.value", -0.0, 0.0);
        assert_change(&reverse, 1, "params.a", next, 1.0);
    }
    let evaluated = cli("evaluate", &[&edited]);
    assert_output(&evaluated, 0, -0.0);
    assert_output(&evaluated, 1, 10.0);
    assert_eq!(fs::read(&source).unwrap(), source_bytes);
    assert_eq!(fs::read(&edited).unwrap(), edited_bytes);

    write_request(
        &request,
        json!([
            {"op":"set","node":"0","input":"value","value":0.0},
            {"op":"set","node":"1","input":"a","value":1.0}
        ]),
    );
    let result = cli("apply", &[&edited, &request, &restored]);
    assert_output(&result, 0, 0.0);
    assert_output(&result, 1, 10.0);
    let before = fs::read(&restored).unwrap();
    for command in ["diff", "diff-content"] {
        let report = cli(command, &[&source, &restored]);
        assert_eq!(report["changed"], false);
        assert_eq!(report["change_count"], 0);
        assert_eq!(report["changes"], json!([]));
        assert_eq!(report["evaluation_roots"], json!([]));
    }
    assert_eq!(fs::read(&source).unwrap(), source_bytes);
    assert_eq!(fs::read(&edited).unwrap(), edited_bytes);
    assert_eq!(fs::read(&restored).unwrap(), before);
}
