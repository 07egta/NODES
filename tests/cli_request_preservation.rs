//! Execute the actual CLI and check input bytes across rejected writes.
use nodes::{
    cluster,
    model::{Graph, NodeKind},
};
use serde_json::{Value, json};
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
            "nodes-request-{}-{stamp}-{seq}",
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

fn cli(command: &str, paths: &[&Path], expected_code: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg(command)
        .args(paths)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(expected_code),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn build_rejects_request_as_destination_including_path_alias() {
    let temp = Temp::new();
    let request = temp.0.join("build.json");
    let alias = temp.0.join("sub").join("..").join("build.json");
    fs::create_dir(temp.0.join("sub")).unwrap();
    let bytes = include_bytes!("../examples/interop/ai-add.json");
    fs::write(&request, bytes).unwrap();
    for destination in [&request, &alias] {
        let result = cli("build", &[&request, destination], 1);
        assert_eq!(result["error"]["code"], "invalid_destination");
        assert_eq!(fs::read(&request).unwrap(), bytes.as_slice());
    }
    let project = temp.0.join("output.morph");
    cli("build", &[&request, &project], 0);
    assert_eq!(fs::read(&request).unwrap(), bytes.as_slice());
}

#[test]
fn apply_protects_request_but_allows_in_place_project_save() {
    let temp = Temp::new();
    let build = temp.0.join("build.json");
    let project = temp.0.join("project.morph");
    let edit = temp.0.join("edit.json");
    fs::write(&build, include_bytes!("../examples/interop/ai-add.json")).unwrap();
    cli("build", &[&build, &project], 0);
    let before = fs::read(&project).unwrap();
    let bytes =
        br#"{"api_version":1,"edits":[{"op":"set","node":"0","input":"value","value":11}]}"#;
    fs::write(&edit, bytes).unwrap();
    let result = cli("apply", &[&project, &edit, &edit], 1);
    assert_eq!(result["error"]["code"], "invalid_destination");
    assert_eq!(fs::read(&edit).unwrap(), bytes.as_slice());
    assert_eq!(fs::read(&project).unwrap(), before);
    cli("apply", &[&project, &edit, &project], 0);
    assert_ne!(fs::read(&project).unwrap(), before);
    assert_eq!(fs::read(&edit).unwrap(), bytes.as_slice());
    cli("validate", &[&project], 0);
}

fn package_cli(command: &str, paths: &[&Path]) -> (i32, Value) {
    let output = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg(command)
        .args(paths)
        .output()
        .unwrap();
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["cli_version"], 1);
    (output.status.code().unwrap(), response)
}

#[test]
fn package_commands_protect_original_artifacts_at_direct_and_aliased_paths() {
    let temp = Temp::new();
    let path = temp.0.clone();
    let manifest = path.join("manifest.json");
    let part = path.join("number.morphpart");
    let package = path.join("number.nodespkg");
    let another = path.join("relative");
    fs::create_dir(&another).unwrap();
    let manifest_bytes = serde_json::to_vec(&json!({
        "id": "fixture.number", "version": "1.0.0", "title": "数値部品",
        "author": "QA fixture", "description": "", "license": "MIT"
    }))
    .unwrap();
    fs::write(&manifest, &manifest_bytes).unwrap();
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let instance = cluster::group_nodes(&mut graph, &[number], "Number part").unwrap();
    let root = graph.node(instance).unwrap().cluster.unwrap();
    let part_bytes = cluster::export_part(&graph, root).unwrap();
    fs::write(&part, part_bytes.as_bytes()).unwrap();
    assert_eq!(package_cli("pack-part", &[&manifest, &part, &package]).0, 0);
    let archive_bytes = fs::read(&package).unwrap();

    for (input, command) in [
        (&manifest, "pack-part"),
        (&part, "pack-part"),
        (&package, "unpack-part"),
    ] {
        let alias = another.join("..").join(input.file_name().unwrap());
        assert_eq!(
            fs::canonicalize(input).unwrap(),
            fs::canonicalize(&alias).unwrap()
        );
        for destination in [input, &alias] {
            let args = if command == "pack-part" {
                vec![manifest.as_path(), part.as_path(), destination.as_path()]
            } else {
                vec![package.as_path(), destination.as_path()]
            };
            let (status, response) = package_cli(command, &args);
            assert_eq!(status, 1, "{command}: {response}");
            assert_eq!(response["error"]["code"], "invalid_destination");
            assert_eq!(fs::read(&manifest).unwrap(), manifest_bytes);
            assert_eq!(fs::read(&part).unwrap(), part_bytes.as_bytes());
            assert_eq!(fs::read(&package).unwrap(), archive_bytes);
        }
    }
    let restored = path.join("restored.morphpart");
    fs::write(&restored, b"unrelated output may be explicitly replaced").unwrap();
    assert_eq!(package_cli("unpack-part", &[&package, &restored]).0, 0);
    assert_eq!(fs::read(&restored).unwrap(), part_bytes.as_bytes());
    assert_eq!(package_cli("inspect-package", &[&package]).0, 0);
}
