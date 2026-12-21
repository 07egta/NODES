//! Regression tests for the ordinary native v1 project format.
use nodes::annotations::Note;
use nodes::cluster::{ClusterDef, ClusterPort, ClusterTarget};
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{self, Project};
use serde_json::{Value as Json, json};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "nodes-native-v1-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn decode(value: &Json) -> Result<Project, String> {
    persistence::decode_project(&serde_json::to_vec(value).unwrap())
}

fn fixed_closest_point() -> (Project, NodeId, NodeId, NodeId) {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let other = graph.add(NodeKind::Point, [0., 100.]).unwrap();
    let fixed = graph.add(NodeKind::ClosestPoint, [100., 0.]).unwrap();
    graph.connect(source, fixed, "candidates").unwrap();
    graph.connect(other, fixed, "queries").unwrap();
    graph
        .bake_node(fixed, &Tree::single(Value::Point([1., 2., 3.])))
        .unwrap();
    (Project::new("固定値の移行", graph), source, other, fixed)
}

fn cluster_project() -> (Project, NodeId, NodeId) {
    let mut inner = Graph::default();
    let first = inner.add(NodeKind::ClosestPoint, [0., 0.]).unwrap();
    let second = inner.add(NodeKind::ClosestPoint, [100., 0.]).unwrap();
    let mut graph = Graph::default();
    graph.clusters.push(ClusterDef {
        id: 1,
        name: "共有入力".into(),
        graph: inner,
        inputs: vec![ClusterPort {
            node: first,
            key: "candidates".into(),
            label: "点群".into(),
            additional_targets: vec![ClusterTarget {
                node: second,
                key: "candidates".into(),
            }],
        }],
        output: first,
    });
    (Project::new("クラスタの移行", graph), first, second)
}

#[test]
fn legacy_fixed_input_names_are_migrated_and_restored() {
    let (expected, source, other, fixed) = fixed_closest_point();
    let mut old = serde_json::to_value(&expected).unwrap();
    old["graph"]["nodes"][2]["baked"]["inputs"] = json!({
        "points": source,
        "targets": other
    });
    let mut loaded = decode(&old).unwrap();
    assert_eq!(loaded, expected);
    let canonical = persistence::encode_normal_copy(&loaded).unwrap();
    let reloaded = persistence::decode_project(&canonical).unwrap();
    assert_eq!(reloaded, loaded);
    assert_eq!(
        persistence::encode_normal_copy(&reloaded).unwrap(),
        canonical
    );

    loaded.graph.unbake_node(fixed).unwrap();
    let node = loaded.graph.node(fixed).unwrap();
    assert_eq!(node.inputs.get("candidates"), Some(&source));
    assert_eq!(node.inputs.get("queries"), Some(&other));
    assert!(node.baked.is_none());
}

#[test]
fn fixed_alias_conflict_is_rejected_but_identical_source_is_allowed() {
    let (expected, source, other, _) = fixed_closest_point();
    let mut old = serde_json::to_value(&expected).unwrap();
    old["graph"]["nodes"][2]["baked"]["inputs"]["points"] = json!(source);
    assert_eq!(decode(&old).unwrap(), expected);
    old["graph"]["nodes"][2]["baked"]["inputs"]["points"] = json!(other);
    assert!(decode(&old).unwrap_err().contains("競合"));
}

#[test]
fn cluster_primary_and_additional_targets_migrate_together() {
    let (expected, _, _) = cluster_project();
    let mut old = serde_json::to_value(&expected).unwrap();
    old["graph"]["clusters"][0]["inputs"][0]["key"] = json!("points");
    old["graph"]["clusters"][0]["inputs"][0]["additional_targets"][0]["key"] = json!("points");
    let loaded = decode(&old).unwrap();
    assert_eq!(loaded, expected);
    let bytes = persistence::encode_normal_copy(&loaded).unwrap();
    assert_eq!(persistence::decode_project(&bytes).unwrap(), expected);
}

#[test]
fn cluster_alias_collision_does_not_discard_a_target() {
    let (expected, first, _) = cluster_project();
    let mut old = serde_json::to_value(&expected).unwrap();
    old["graph"]["clusters"][0]["inputs"][0]["additional_targets"][0] = json!({
        "node": first,
        "key": "points"
    });
    assert!(decode(&old).is_err());
}

fn nested_fixed_project() -> (Project, NodeId) {
    let mut inner = Graph::default();
    let id = inner.add(NodeKind::Number, [0., 0.]).unwrap();
    inner
        .bake_node(id, &Tree::single(Value::Number(-0.0)))
        .unwrap();
    inner.notes.push(Note {
        text: "内部メモ".into(),
        position: [20., 30.],
        title: String::new(),
    });
    let mut graph = Graph::default();
    graph.clusters.push(ClusterDef {
        id: 1,
        name: "内部データ".into(),
        graph: inner,
        inputs: Vec::new(),
        output: id,
    });
    (Project::new("内部固定値", graph), id)
}

#[test]
fn nested_fixed_values_and_annotations_roundtrip_with_stable_bytes() {
    let (project, id) = nested_fixed_project();
    let temp = TempDir::new();
    let path = temp.0.join("作品.morph");
    let encoded = persistence::encode_normal_copy(&project).unwrap();
    persistence::save(&path, &project).unwrap();
    assert_eq!(fs::read(&path).unwrap(), encoded);
    let loaded = persistence::load(&path).unwrap();
    assert_eq!(loaded, project);
    let node = loaded.graph.clusters[0].graph.node(id).unwrap();
    let stored = &node.baked.as_ref().unwrap().data;
    assert_eq!(
        stored["branches"][0]["items"][0]["value"]
            .as_f64()
            .unwrap()
            .to_bits(),
        (-0.0_f64).to_bits()
    );
    assert_eq!(persistence::encode_normal_copy(&loaded).unwrap(), encoded);
}

#[test]
fn broken_nested_payload_is_rejected_on_read_and_before_save() {
    let (mut project, id) = nested_fixed_project();
    let temp = TempDir::new();
    let path = temp.0.join("good.morph");
    persistence::save(&path, &project).unwrap();
    let before = fs::read(&path).unwrap();

    let mut old = serde_json::to_value(&project).unwrap();
    old["graph"]["clusters"][0]["graph"]["nodes"][0]["baked"]["data"] =
        json!({"branches": [{"path": [0], "items": [{"type": "number", "value": "broken"}]}]});
    let bad_bytes = serde_json::to_vec(&old).unwrap();
    let source = temp.0.join("broken.morph");
    fs::write(&source, &bad_bytes).unwrap();
    assert!(
        persistence::load(&source)
            .unwrap_err()
            .contains("内部データ")
    );
    assert_eq!(fs::read(&source).unwrap(), bad_bytes);

    project.graph.clusters[0]
        .graph
        .node_mut(id)
        .unwrap()
        .baked
        .as_mut()
        .unwrap()
        .data = json!({"branches": "broken"}).into();
    assert!(persistence::encode_normal_copy(&project).is_err());
    assert!(persistence::save(&path, &project).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn invalid_nested_annotation_cannot_be_serialized_or_opened() {
    let (mut project, _) = nested_fixed_project();
    let mut old = serde_json::to_value(&project).unwrap();
    old["graph"]["clusters"][0]["graph"]["notes"][0]["position"] = json!([1_000_001.0, 0.0]);
    assert!(decode(&old).unwrap_err().contains("メモの位置"));
    project.graph.clusters[0].graph.notes[0].position[0] = f32::NAN;
    assert!(persistence::encode_normal_copy(&project).is_err());
}

#[test]
fn unknown_structural_fields_and_future_versions_fail_without_downgrade() {
    let (project, _, _) = cluster_project();
    let mut old = serde_json::to_value(&project).unwrap();
    old["graph"]["clusters"][0]["inputs"][0]["future_port"] = json!("value");
    assert!(decode(&old).is_err());
    old["schema_version"] = json!(99);
    assert!(decode(&old).unwrap_err().contains("v99"));
}

#[test]
fn legacy_cluster_frozen_external_link_is_not_rejected_as_local_link() {
    let (project, source, _, fixed) = fixed_closest_point();
    let mut inner = project.graph;
    inner.nodes.retain(|node| node.id == fixed);
    let mut graph = Graph::default();
    graph.clusters.push(ClusterDef {
        id: 1,
        name: "過去の選択範囲".into(),
        graph: inner,
        inputs: Vec::new(),
        output: fixed,
    });
    let expected = Project::new("外部参照の残る固定値", graph);
    let mut old = serde_json::to_value(&expected).unwrap();
    let inputs = &mut old["graph"]["clusters"][0]["graph"]["nodes"][0]["baked"]["inputs"];
    inputs.as_object_mut().unwrap().remove("candidates");
    inputs["points"] = json!(source);
    assert_eq!(decode(&old).unwrap(), expected);
}
