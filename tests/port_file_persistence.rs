use nodes::engine::Evaluator;
use nodes::model::{DataType, Graph, NodeKind, Tree, Value};
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluator, PortProject, PortRef, X_PORT, Z_PORT,
    declared_outputs,
};
use nodes::persistence::{
    self, MAX_PROJECT_BYTES, Project,
    ports::{PortFile, SourceFormat, save_copy, save_legacy_copy},
};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

const V1: &[u8] = include_bytes!("fixtures/morph_1045_v1.morph");
const V2: &[u8] = include_bytes!("fixtures/morph_1045_v2.json");
static NEXT: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "nodes-port-file-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn historical_v1_fixture_migrates_and_evaluates_without_overwrite() {
    let dir = Scratch::new();
    let original = dir.0.join("old.morph");
    let migrated = dir.0.join("new.morph");
    let legacy_copy = dir.0.join("compatible.morph");
    fs::write(&original, V1).unwrap();
    let expected = persistence::load(&original).unwrap();
    let mut opened = PortFile::open(&original).unwrap();
    assert_eq!(opened.source_format(), SourceFormat::LegacyV1);
    assert_eq!(opened.document().to_legacy().unwrap(), expected);
    assert!(opened.save().is_err());
    assert!(save_copy(&original, opened.document()).is_err());
    assert_eq!(fs::read(&original).unwrap(), V1);

    save_copy(&migrated, opened.document()).unwrap();
    let copy = PortFile::open(&migrated).unwrap();
    assert_eq!(copy.source_format(), SourceFormat::TaggedV2);
    assert_eq!(copy.document(), opened.document());
    assert_eq!(
        copy.document().encode().unwrap(),
        fs::read(&migrated).unwrap()
    );
    save_legacy_copy(&legacy_copy, copy.document()).unwrap();
    let restored = persistence::load(&legacy_copy).unwrap();
    assert_eq!(restored, expected);
    assert!(persistence::same_parameter_bits(
        &restored.graph,
        &expected.graph
    ));
    let old = Evaluator::default().evaluate(&expected.graph, &|| false);
    let new = Evaluator::default().evaluate(&restored.graph, &|| false);
    assert!(old.outputs.values().all(Result::is_ok));
    assert_eq!(old.outputs, new.outputs);
    assert_eq!(fs::read(&original).unwrap(), V1);
}

#[test]
fn historical_v2_xyz_retains_order_names_types_and_independent_values() {
    let dir = Scratch::new();
    let path = dir.0.join("xyz.morph");
    fs::write(&path, V2).unwrap();
    let mut file = PortFile::open(&path).unwrap();
    let original = file.document().clone();
    assert_eq!(file.source_format(), SourceFormat::TaggedV2);
    assert_eq!(
        original.wires[0].from,
        PortRef {
            node: 0,
            port: X_PORT
        }
    );
    assert_eq!(
        original.wires[1].from,
        PortRef {
            node: 0,
            port: Z_PORT
        }
    );
    file.document_mut().wires.reverse();
    file.save().unwrap();
    let backup = dir.0.join(".nodes-backups/xyz.morph/previous.morph");
    assert_eq!(fs::read(backup).unwrap(), V2);
    let saved = file.document().clone();
    file.reload().unwrap();
    assert_eq!(file.document(), &saved);
    assert_eq!(file.document().wires[0], original.wires[1]);
    assert_eq!(file.document().wires[1], original.wires[0]);
    let ports = declared_outputs(file.document().project.graph.node(0).unwrap().kind);
    for (id, name) in [(X_PORT, "X"), (Z_PORT, "Z")] {
        let port = ports.iter().find(|p| p.id == id).unwrap();
        assert_eq!(port.label, name);
        assert_eq!(port.kind, DataType::Number);
    }
    let evaluated = PortEvaluator::default()
        .evaluate(file.document(), &[], &|| false)
        .unwrap();
    for (node, expected) in [(1, 102.), (2, 219.)] {
        let actual = evaluated.outputs[&PortRef::primary(node)].as_ref().unwrap();
        assert_eq!(actual, &Tree::single(Value::Number(expected)));
    }
    let copy = dir.0.join("clone.morph");
    save_copy(&copy, file.document()).unwrap();
    assert_eq!(PortFile::open(&copy).unwrap().document(), &saved);
    assert!(save_copy(&copy, &original).is_err());
    assert!(save_legacy_copy(&dir.0.join("lossy.morph"), &saved).is_err());
    assert!(!dir.0.join("lossy.morph").exists());
    assert!(persistence::load(&path).is_err());
}

#[test]
fn dispatch_muted_consumer_and_named_outputs_survive_manual_save() {
    let dir = Scratch::new();
    let path = dir.0.join("dispatch.morph");
    let mut graph = Graph::default();
    let list = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let pattern = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let dispatch = graph.add(NodeKind::SetDispatch, [0.; 2]).unwrap();
    let a_sink = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
    let b_sink = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
    graph
        .bake_node(list, &Tree::single(Value::Number(42.)))
        .unwrap();
    graph
        .bake_node(pattern, &Tree::single(Value::Number(1.)))
        .unwrap();
    let mut doc = PortProject::from_legacy(Project::new("dispatch", graph)).unwrap();
    let a = PortRef {
        node: dispatch,
        port: DISPATCH_A_PORT,
    };
    let b = PortRef {
        node: dispatch,
        port: DISPATCH_B_PORT,
    };
    doc.connect(PortRef::primary(list), dispatch, "list")
        .unwrap();
    doc.connect(PortRef::primary(pattern), dispatch, "pattern")
        .unwrap();
    doc.connect(a, a_sink, "value").unwrap();
    doc.connect(b, b_sink, "value").unwrap();
    let ports = declared_outputs(NodeKind::SetDispatch);
    assert!(
        ports
            .iter()
            .any(|p| p.id == a.port && p.label == "A" && p.kind == DataType::Any)
    );
    assert!(
        ports
            .iter()
            .any(|p| p.id == b.port && p.label == "B" && p.kind == DataType::Any)
    );
    let before = PortEvaluator::default()
        .evaluate(&doc, &[], &|| false)
        .unwrap();
    save_copy(&path, &doc).unwrap();
    let mut opened = PortFile::open(&path).unwrap();
    opened
        .document_mut()
        .project
        .graph
        .node_mut(b_sink)
        .unwrap()
        .off = true;
    opened.save().unwrap();
    opened.reload().unwrap();
    assert_eq!(opened.document().wires, doc.wires);
    let muted = PortEvaluator::default()
        .evaluate(opened.document(), &[], &|| false)
        .unwrap();
    for key in [a, b, PortRef::primary(a_sink)] {
        assert_eq!(muted.outputs[&key], before.outputs[&key]);
    }
    assert!(
        muted.outputs[&PortRef::primary(b_sink)]
            .as_ref()
            .unwrap()
            .branches
            .is_empty()
    );
    opened
        .document_mut()
        .project
        .graph
        .node_mut(b_sink)
        .unwrap()
        .off = false;
    opened.save().unwrap();
    opened.reload().unwrap();
    let restored = PortEvaluator::default()
        .evaluate(opened.document(), &[], &|| false)
        .unwrap();
    assert_eq!(restored.outputs, before.outputs);
}

#[test]
fn invalid_reload_and_stale_save_leave_document_and_disk_unchanged() {
    let dir = Scratch::new();
    let path = dir.0.join("original.morph");
    fs::write(&path, V2).unwrap();
    let mut opened = PortFile::open(&path).unwrap();
    let initial = opened.document().clone();
    let json: serde_json::Value = serde_json::from_slice(V2).unwrap();
    let mut bad_node = json.clone();
    bad_node["project"]["graph"]["nodes"][0]["kind"] = "unknown_future_node".into();
    let mut bad_port = json.clone();
    bad_port["wires"][0]["from"]["port"] = 999.into();
    let mut duplicate = json.clone();
    duplicate["wires"]
        .as_array_mut()
        .unwrap()
        .push(json["wires"][0].clone());
    let mut unknown_format = json;
    unknown_format["format"] = "other-format".into();
    let mut malformed = vec![b"{".to_vec(), vec![b' '; MAX_PROJECT_BYTES + 1]];
    for bad in [bad_node, bad_port, duplicate, unknown_format] {
        malformed.push(serde_json::to_vec(&bad).unwrap());
    }
    for bytes in malformed {
        fs::write(&path, &bytes).unwrap();
        assert!(opened.reload().is_err());
        assert_eq!(opened.document(), &initial);
        assert!(opened.save().is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    let mut competing = initial.clone();
    competing.project.name = "external change".into();
    let bytes = competing.encode().unwrap();
    fs::write(&path, &bytes).unwrap();
    assert!(opened.save().is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert!(!dir.0.join(".nodes-backups").exists());
    opened.reload().unwrap();
    assert_eq!(opened.document(), &competing);
    opened.document_mut().project.name = "authorized edit".into();
    opened.save().unwrap();
    assert_eq!(
        fs::read(dir.0.join(".nodes-backups/original.morph/previous.morph")).unwrap(),
        bytes
    );
    assert_eq!(
        PortFile::open(&path).unwrap().document().project.name,
        "authorized edit"
    );
}

#[test]
fn duplicate_json_map_members_are_rejected_without_normalizing_source() {
    let dir = Scratch::new();
    let legacy = dir.0.join("duplicate-legacy.morph");
    let tagged = dir.0.join("duplicate-tagged.morph");
    let old = std::str::from_utf8(V1).unwrap();
    let bad_legacy = old.replacen(
        "\"height\": 104.0",
        "\"height\": 104.0, \"height\": 105.0",
        1,
    );
    assert_ne!(bad_legacy, old);
    fs::write(&legacy, &bad_legacy).unwrap();
    let error = PortFile::open(&legacy).unwrap_err();
    assert!(error.contains("duplicate JSON object member"));
    assert_eq!(fs::read(&legacy).unwrap(), bad_legacy.as_bytes());

    fs::write(&tagged, V2).unwrap();
    let mut opened = PortFile::open(&tagged).unwrap();
    let original = opened.document().clone();
    let valid = std::str::from_utf8(V2).unwrap();
    // Escaped and literal spellings identify the same decoded member.
    let bad_tagged = valid.replacen("\"x\":2.0", "\"x\":2.0,\"\\u0078\":2.0", 1);
    assert_ne!(bad_tagged, valid);
    fs::write(&tagged, &bad_tagged).unwrap();
    assert!(
        opened
            .reload()
            .unwrap_err()
            .contains("duplicate JSON object member")
    );
    assert_eq!(opened.document(), &original);
    assert!(opened.save().is_err());
    assert_eq!(fs::read(&tagged).unwrap(), bad_tagged.as_bytes());
    assert!(!dir.0.join(".nodes-backups").exists());
}

#[test]
fn invalid_edits_cannot_publish_or_rotate_previous_backup() {
    let dir = Scratch::new();
    let path = dir.0.join("valid.morph");
    let copy = dir.0.join("invalid-copy.morph");
    fs::write(&path, V2).unwrap();
    let mut opened = PortFile::open(&path).unwrap();
    let original = opened.document().clone();
    opened.document_mut().wires[0].from.port = u32::MAX;
    assert!(opened.save().is_err());
    assert!(save_copy(&copy, opened.document()).is_err());
    assert!(!copy.exists());
    assert_eq!(fs::read(&path).unwrap(), V2);
    assert!(!dir.0.join(".nodes-backups").exists());

    opened.reload().unwrap();
    assert_eq!(opened.document(), &original);
}
