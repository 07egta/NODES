//! CLI v1 contract for saved numeric fallbacks on wired inputs.
//! This is not a typed string/bool API: toggles accept the numeric values 0/1.
//! Read back stored values through the existing diff command, independently of
//! the evaluator's output preview. No UI, graph model or evaluator changes.

use serde_json::{Value as Json, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Workspace(PathBuf);

impl Workspace {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nodes-param-fallback-{}-{stamp}-{sequence}",
            std::process::id()
        ));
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

fn invoke(command: &str, paths: &[&Path]) -> (Output, Json) {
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
    assert_eq!(report["cli_version"], 1);
    assert_eq!(report["api_version"], 1);
    assert_eq!(report["command"], command);
    (output, report)
}

fn success(command: &str, paths: &[&Path]) -> Json {
    let (output, report) = invoke(command, paths);
    assert!(output.status.success(), "{command}: {report}");
    assert_eq!(report["ok"], true);
    report["result"].clone()
}

fn assert_scalar(report: &Json, id: u64, expected: f64) {
    let node = report["evaluation"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["node_id"] == id)
        .unwrap();
    let data = &node["data"];
    assert_eq!(data["item_count"], 1);
    assert_eq!(data["preview"][0]["kind"], "number");
    assert_eq!(
        data["preview"][0]["value"].as_f64(),
        Some(expected),
        "node {id}: {data}"
    );
}

fn write_request(path: &Path, edits: Json) {
    fs::write(
        path,
        serde_json::to_vec(&json!({"api_version": 1, "edits": edits})).unwrap(),
    )
    .unwrap();
}

fn baseline(workspace: &Workspace) -> PathBuf {
    let request = workspace.path("build.json");
    let source = workspace.path("source.morph");
    write_request(
        &request,
        json!([
            {"op":"add","alias":"number","kind":"number","position":[0,0]},
            {"op":"add","alias":"toggle","kind":"param_toggle","position":[0,100]},
            {"op":"add","alias":"sum","kind":"add","position":[200,0]},
            {"op":"set","node":"number","input":"value","value":4},
            {"op":"connect","from":"number","to":"sum","input":"a"},
            {"op":"connect","from":"toggle","to":"sum","input":"b"}
        ]),
    );
    let report = success("build", &[&request, &source]);
    assert_scalar(&report, 0, 4.0);
    assert_scalar(&report, 1, 0.0);
    assert_scalar(&report, 2, 4.0);
    source
}

fn apply(request: &Path, source: &Path, destination: &Path, edits: Json) -> Json {
    write_request(request, edits);
    success("apply", &[source, request, destination])
}

fn assert_parameter_change(report: &Json, id: u64, field: &str, before: f64, after: f64) {
    let changes = report["changes"].as_array().unwrap();
    let change = changes
        .iter()
        .find(|change| change["node_id"] == id && change["field"] == field)
        .unwrap_or_else(|| panic!("missing {id}:{field} in {report}"));
    assert_eq!(change["scope"], "node");
    assert_eq!(change["class"], "evaluation");
    assert_eq!(change["operation"], "change");
    assert_eq!(change["before"].as_f64(), Some(before));
    assert_eq!(change["after"].as_f64(), Some(after));
}

#[test]
fn stored_fallbacks_are_readable_but_wires_win_until_disconnected() {
    let workspace = Workspace::new();
    let source = baseline(&workspace);
    let source_bytes = fs::read(&source).unwrap();
    let request = workspace.path("edit.json");
    let wired = workspace.path("wired.morph");
    let unwired = workspace.path("unwired.morph");
    let reset = workspace.path("reset.morph");

    let edited = apply(
        &request,
        &source,
        &wired,
        json!([
            {"op":"set","node":"2","input":"a","value":2.25},
            {"op":"set","node":"2","input":"b","value":3.5},
            {"op":"set","node":"1","input":"on","value":1}
        ]),
    );
    assert_scalar(&edited, 0, 4.0);
    assert_scalar(&edited, 1, 1.0);
    assert_scalar(&edited, 2, 5.0); // Not 2.25 + 3.5.
    let stored = success("diff", &[&source, &wired]);
    assert_eq!(stored["evaluation_performed"], false);
    assert_eq!(stored["change_count"], 3);
    assert_parameter_change(&stored, 1, "params.on", 0.0, 1.0);
    assert_parameter_change(&stored, 2, "params.a", 0.0, 2.25);
    assert_parameter_change(&stored, 2, "params.b", 10.0, 3.5);
    assert_scalar(&success("evaluate", &[&wired]), 2, 5.0);

    let disconnected = apply(
        &request,
        &wired,
        &unwired,
        json!([
            {"op":"disconnect","to":"2","input":"a"},
            {"op":"disconnect","to":"2","input":"b"}
        ]),
    );
    assert_scalar(&disconnected, 2, 5.75);
    assert_scalar(&success("evaluate", &[&unwired]), 2, 5.75);
    let changes = success("diff", &[&wired, &unwired]);
    assert_eq!(changes["change_count"], 2);
    for change in changes["changes"].as_array().unwrap() {
        assert_eq!(change["node_id"], 2);
        assert!(matches!(
            change["field"].as_str(),
            Some("inputs.a" | "inputs.b")
        ));
        assert_eq!(change["operation"], "remove");
    }

    let restored = apply(
        &request,
        &unwired,
        &reset,
        json!([
            {"op":"reset","node":"2","input":"a"},
            {"op":"reset","node":"2","input":"b"},
            {"op":"reset","node":"1","input":"on"}
        ]),
    );
    assert_scalar(&restored, 1, 0.0);
    assert_scalar(&restored, 2, 10.0);
    assert_scalar(&success("evaluate", &[&reset]), 2, 10.0);
    let restored_params = success("diff", &[&unwired, &reset]);
    assert_eq!(restored_params["change_count"], 3);
    assert_parameter_change(&restored_params, 1, "params.on", 1.0, 0.0);
    assert_parameter_change(&restored_params, 2, "params.a", 2.25, 0.0);
    assert_parameter_change(&restored_params, 2, "params.b", 3.5, 10.0);
    assert_eq!(fs::read(&source).unwrap(), source_bytes);
}

#[test]
fn invalid_wired_fallbacks_and_toggle_values_do_not_commit_any_edit() {
    let workspace = Workspace::new();
    let source = baseline(&workspace);
    let before = fs::read(&source).unwrap();
    let request = workspace.path("bad.json");
    let destination = workspace.path("existing.morph");
    fs::write(&destination, &before).unwrap();
    // The string/boolean JSON values are not supported by Edit::Set in v1.
    // Validation of numeric range/integrality still applies to shadowed fallbacks.
    let cases = [
        ("2", "a", r#""日本語""#, "invalid_request"),
        ("2", "a", r#""2.25""#, "invalid_request"),
        ("2", "a", "null", "invalid_request"),
        ("2", "a", "[]", "invalid_request"),
        ("2", "a", "{}", "invalid_request"),
        ("2", "a", "1e400", "invalid_request"),
        ("2", "a", "1000001", "apply_failed"),
        ("2", "a", "-1000001", "apply_failed"),
        ("1", "on", "true", "invalid_request"),
        ("1", "on", "false", "invalid_request"),
        ("1", "on", "0.5", "apply_failed"),
        ("1", "on", "-1", "apply_failed"),
        ("1", "on", "2", "apply_failed"),
    ];
    for (node, input, value, code) in cases {
        let bytes = format!(
            r#"{{"api_version":1,"edits":[{{"op":"set","node":"0","input":"value","value":8}},{{"op":"set","node":"{node}","input":"{input}","value":{value}}}]}}"#
        );
        fs::write(&request, bytes).unwrap();
        for target in [&source, &destination] {
            let (output, report) = invoke("apply", &[&source, &request, target]);
            assert_eq!(output.status.code(), Some(1), "{input}={value}: {report}");
            assert_eq!(report["ok"], false);
            assert_eq!(report["error"]["code"], code, "{input}={value}: {report}");
            assert!(
                report["error"]["message"]
                    .as_str()
                    .is_some_and(|message| !message.is_empty())
            );
            assert_eq!(fs::read(&source).unwrap(), before);
            assert_eq!(fs::read(&destination).unwrap(), before);
        }
    }
    assert_scalar(&success("evaluate", &[&source]), 2, 4.0);
    assert_scalar(&success("evaluate", &[&destination]), 2, 4.0);
}
