//! On-disk native reference integrity at the existing v1 and tagged-v2 readers.
use nodes::multi_port::{PortProject, PortRef, X_PORT};
use nodes::persistence::{self, Project};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

const V1: &[u8] = include_bytes!("fixtures/native_reference_valid_v1.morph");
const V2: &[u8] = include_bytes!("fixtures/native_reference_valid_v2.morph");
const BAD_V1: &[u8] = include_bytes!("fixtures/native_reference_bad_v1.morph");
const BAD_V2: &[u8] = include_bytes!("fixtures/native_reference_bad_v2.morph");

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        loop {
            let id = SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "nodes-native-reference-{}-{id}",
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("cannot create fixture directory: {error}"),
            }
        }
    }

    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn parse(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap()
}

fn assert_error<T: std::fmt::Debug>(result: Result<T, String>, expected: &str) {
    let error = result.unwrap_err();
    assert!(
        error.contains(expected),
        "expected {expected:?}, got {error:?}"
    );
}

fn assert_bad_v1(dir: &TempDir, bytes: &[u8], expected: &str) {
    let path = dir.write("broken-v1.morph", bytes);
    assert_error(persistence::decode_project(bytes), expected);
    assert_error(persistence::load(&path), expected);
    assert_error(PortProject::decode(bytes), expected);
    assert_error(PortProject::load(&path), expected);
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

fn assert_bad_v2(dir: &TempDir, bytes: &[u8], expected: &str) {
    let path = dir.write("broken-v2.morph", bytes);
    assert_error(PortProject::decode(bytes), expected);
    assert_error(PortProject::load(&path), expected);
    assert_error(PortProject::load_tagged(&path), expected);
    assert_error(
        PortProject::load_tagged_with_cancel(&path, &|| false),
        expected,
    );
    assert_error(persistence::load(&path), "v2");
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn positive_control_preserves_sparse_identity_and_tolerated_annotations() {
    let dir = TempDir::new();
    let path = dir.write("good-v1.morph", V1);
    let project = persistence::load(&path).unwrap();
    assert_eq!(project, persistence::decode_project(V1).unwrap());
    assert_eq!(project.graph.next_id, 131);
    assert_eq!(
        project.graph.nodes.iter().map(|n| n.id).collect::<Vec<_>>(),
        vec![41, 82, 90, 130]
    );
    assert_eq!(project.graph.node(82).unwrap().inputs["a"], 41);
    assert_eq!(project.graph.node(90).unwrap().inputs["in0"], 41);
    assert_eq!(project.controls, vec![999, 41, 41]);
    assert_eq!(project.graph.groups[0].nodes, vec![999, 41, 41]);
    assert_eq!(project.graph.clusters[0].inputs[0].targets().count(), 2);

    let tagged_path = dir.write("good-v2.morph", V2);
    let tagged = PortProject::load_tagged(&tagged_path).unwrap();
    assert_eq!(tagged, PortProject::load(&tagged_path).unwrap());
    assert_eq!(tagged.wires.len(), 2);
    assert_eq!(
        tagged.wires[0].from,
        PortRef {
            node: 130,
            port: X_PORT
        }
    );
    assert_eq!(tagged.wires[0].to, 82);
    assert_eq!(tagged.wires[0].input, "a");
    assert_eq!(tagged.wires[1].from, PortRef::primary(41));
    assert_eq!(tagged.wires[1].to, 90);
    assert_eq!(tagged.wires[1].input, "in0");
    assert_eq!(tagged.project.controls, project.controls);
    assert_eq!(fs::read(path).unwrap(), V1);
    assert_eq!(fs::read(tagged_path).unwrap(), V2);
}

#[test]
fn legacy_missing_duplicate_and_out_of_range_ids_fail_closed() {
    let dir = TempDir::new();
    assert_bad_v1(&dir, BAD_V1, "存在しないノード");

    let mut value = parse(V1);
    value["graph"]["nodes"][1]["inputs"] = json!({"nonexistent": 41});
    assert_bad_v1(&dir, &serde_json::to_vec(&value).unwrap(), "不明な入力");

    let mut value = parse(V1);
    value["graph"]["nodes"][1]["id"] = json!(41);
    assert_bad_v1(&dir, &serde_json::to_vec(&value).unwrap(), "ID が重複");

    let mut value = parse(V1);
    value["graph"]["next_id"] = json!(130);
    assert_bad_v1(&dir, &serde_json::to_vec(&value).unwrap(), "次のノード ID");

    let mut value = parse(V1);
    value["graph"]["nodes"][1]["inputs"]["a"] = json!(u64::MAX);
    assert_bad_v1(
        &dir,
        &serde_json::to_vec(&value).unwrap(),
        "存在しないノード",
    );

    // Keep the raw duplicate member; parsing through Value would discard it.
    let duplicate =
        std::str::from_utf8(V1)
            .unwrap()
            .replacen("\"id\": 41", "\"id\": 999, \"id\": 41", 1);
    assert_bad_v1(&dir, duplicate.as_bytes(), "duplicate field");
    let duplicate =
        std::str::from_utf8(V1)
            .unwrap()
            .replacen("\"a\": 41", "\"a\": 999, \"a\": 41", 1);
    assert_bad_v1(&dir, duplicate.as_bytes(), "duplicate node map key");
}

#[test]
fn nested_definition_and_exposed_target_references_are_checked() {
    let dir = TempDir::new();
    let mut value = parse(V1);
    value["graph"]["nodes"][2]["cluster"] = json!(999);
    assert_bad_v1(
        &dir,
        &serde_json::to_vec(&value).unwrap(),
        "定義が見つかりません",
    );

    let mut value = parse(V1);
    let definition = value["graph"]["clusters"][0].clone();
    value["graph"]["clusters"]
        .as_array_mut()
        .unwrap()
        .push(definition);
    assert_bad_v1(&dir, &serde_json::to_vec(&value).unwrap(), "定義 ID が重複");

    let mut value = parse(V1);
    value["graph"]["clusters"][0]["output"] = json!(999);
    assert_bad_v1(&dir, &serde_json::to_vec(&value).unwrap(), "出力ノード");

    for key in ["node", "key"] {
        let mut value = parse(V1);
        let target = &mut value["graph"]["clusters"][0]["inputs"][0]["additional_targets"][0];
        let expected = if key == "node" {
            target[key] = json!(999);
            "入力のノードが見つかりません"
        } else {
            target[key] = json!("nonexistent");
            "入力の指定が正しくありません"
        };
        assert_bad_v1(&dir, &serde_json::to_vec(&value).unwrap(), expected);
    }

    let mut value = parse(V1);
    value["graph"]["clusters"][0]["inputs"][0]["additional_targets"][0]["key"] = json!("a");
    assert_bad_v1(
        &dir,
        &serde_json::to_vec(&value).unwrap(),
        "入力の指定が正しくありません",
    );
}

#[test]
fn frozen_restoration_references_are_not_silently_discarded() {
    let dir = TempDir::new();
    let mut value = parse(V1);
    value["graph"]["nodes"][1]["inputs"] = json!({});
    value["graph"]["nodes"][1]["baked"] = json!({
        "inputs": {"a": 41},
        "data": {"branches": [{"path": [0], "items": [{"type": "number", "value": 16.0}]}]}
    });
    let good = serde_json::to_vec(&value).unwrap();
    let path = dir.write("frozen.morph", &good);
    let current: Project = persistence::load(&path).unwrap();
    assert_eq!(
        current
            .graph
            .node(82)
            .unwrap()
            .baked
            .as_ref()
            .unwrap()
            .inputs["a"],
        41
    );

    let mut missing = value.clone();
    missing["graph"]["nodes"][1]["baked"]["inputs"]["a"] = json!(999);
    assert_bad_v1(
        &dir,
        &serde_json::to_vec(&missing).unwrap(),
        "存在しないノード",
    );

    value["graph"]["nodes"][1]["baked"]["inputs"] = json!({"invalid": 41});
    assert_bad_v1(&dir, &serde_json::to_vec(&value).unwrap(), "不明な入力");
    assert_eq!(persistence::load(&path).unwrap(), current);
    assert_eq!(fs::read(path).unwrap(), good);
}

#[test]
fn tagged_source_target_and_port_ids_fail_all_tagged_readers() {
    let dir = TempDir::new();
    assert_bad_v2(&dir, BAD_V2, "unknown source output port");
    let mutations = [
        ("source node", "unknown source node"),
        ("target node", "unknown target node"),
        ("input", "unknown target input port"),
        ("wrong kind port", "unknown source output port"),
        ("duplicate target", "duplicate target input wire"),
        ("duplicate node", "ID が重複"),
    ];
    for (kind, expected) in mutations {
        let mut value = parse(V2);
        match kind {
            "source node" => value["wires"][0]["from"]["node"] = json!(999),
            "target node" => value["wires"][0]["to"] = json!(999),
            "input" => value["wires"][0]["input"] = json!("nonexistent"),
            "wrong kind port" => value["wires"][0]["from"]["node"] = json!(41),
            "duplicate target" => {
                let wire = value["wires"][0].clone();
                value["wires"].as_array_mut().unwrap().push(wire);
            }
            "duplicate node" => value["project"]["graph"]["nodes"][1]["id"] = json!(41),
            _ => unreachable!(),
        }
        assert_bad_v2(&dir, &serde_json::to_vec(&value).unwrap(), expected);
    }
    let duplicate =
        std::str::from_utf8(V2)
            .unwrap()
            .replacen("\"port\": 1", "\"port\": 999, \"port\": 1", 1);
    assert_bad_v2(&dir, duplicate.as_bytes(), "duplicate field");
}

#[test]
fn ordinary_v1_refuses_unintegrated_cad_scene_instead_of_dropping_it() {
    // The independent CAD scene schema (#1134) is now part of a project, so
    // an incomplete scene is refused by that schema rather than as an unknown
    // field. It must still never be dropped.
    let dir = TempDir::new();
    let mut value = parse(V1);
    value["cad_scene"] = json!({"objects": [{"id": 1}, {"id": 1}]});
    assert_bad_v1(&dir, &serde_json::to_vec(&value).unwrap(), "geometry");
}
