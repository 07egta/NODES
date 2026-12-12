use nodes::model::{DataType, Graph, NodeKind};
use nodes::multi_port::native_file::NativePortProject;
use nodes::multi_port::{OutputPort, PortProject, PortRef};
use nodes::persistence::ports::SourceFormat;
use nodes::persistence::ports::native::{NativePortFile, save_copy, save_legacy_copy};
use nodes::persistence::{Project, decode_project, load};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

const V1: &[u8] = include_bytes!("fixtures/morph_1045_v1.morph");
const OLD_V2: &[u8] = include_bytes!("fixtures/morph_1045_ordered_ports.morph");
const NATIVE_V2: &[u8] = include_bytes!("fixtures/morph_1045_native_fanin.morph");
const POINT: u64 = 9_007_199_254_740_993;
static NEXT: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "nodes-native-port-file-{}-{}",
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

fn endpoint(node: u64, port: u32) -> PortRef {
    PortRef { node, port }
}

#[test]
fn literal_v1_migrates_without_rewriting_and_can_export_back() {
    let dir = Scratch::new();
    let original = dir.0.join("旧作品.morph");
    let migrated = dir.0.join("移行済.morph");
    let downgraded = dir.0.join("旧形式コピー.morph");
    fs::write(&original, V1).unwrap();
    let expected = decode_project(V1).unwrap();
    let mut opened = NativePortFile::open(&original).unwrap();
    assert_eq!(opened.source_format(), SourceFormat::LegacyV1);
    assert!(opened.save().is_err());
    assert_eq!(fs::read(&original).unwrap(), V1);
    assert_eq!(opened.document().to_legacy().unwrap(), expected);
    save_copy(&migrated, opened.document()).unwrap();
    let reopened = NativePortFile::open(&migrated).unwrap();
    assert_eq!(reopened.source_format(), SourceFormat::TaggedV2);
    assert_eq!(reopened.document(), opened.document());
    save_legacy_copy(&downgraded, reopened.document()).unwrap();
    assert_eq!(load(&downgraded).unwrap(), expected);
    assert_eq!(fs::read(&original).unwrap(), V1);
}

#[test]
fn existing_tagged_v2_uses_the_same_disk_envelope() {
    let staged = PortProject::decode(OLD_V2).unwrap();
    let native = NativePortProject::decode(OLD_V2).unwrap();
    assert_eq!(native.graph.wires(), staged.wires.as_slice());
    let encoded = native.encode().unwrap();
    assert_eq!(PortProject::decode(&encoded).unwrap(), staged);
    assert_eq!(NativePortProject::decode(&encoded).unwrap(), native);
}

#[test]
fn native_fanin_exact_order_identity_and_partial_disconnect_survive_disk() {
    let dir = Scratch::new();
    let path = dir.0.join("複数接続.morph");
    fs::write(&path, NATIVE_V2).unwrap();
    let mut opened = NativePortFile::open(&path).unwrap();
    let expected = [
        endpoint(POINT, 3),
        endpoint(20, 2),
        endpoint(POINT, 1),
        endpoint(20, 1),
    ];
    assert_eq!(opened.document().graph.incoming(91, "a").unwrap(), expected);
    assert_eq!(
        opened.document().graph.incoming(12, "a").unwrap(),
        [endpoint(POINT, 2)]
    );
    assert_eq!(opened.document().controls, [91, 12]);
    let metadata = opened.document().graph.metadata();
    assert!(metadata.node(20).unwrap().off);
    assert_eq!(metadata.next_id, POINT + 1);
    assert_eq!(
        metadata.node(91).unwrap().params["b"].to_bits(),
        (-0.0_f64).to_bits()
    );
    assert!(PortProject::decode(NATIVE_V2).is_err());
    assert!(decode_project(NATIVE_V2).is_err());
    assert!(opened.document().to_legacy().is_err());
    let reordered = [expected[3], expected[0], expected[2]];
    assert!(
        opened
            .document_mut()
            .graph
            .disconnect(expected[1], 91, "a")
            .unwrap()
    );
    assert!(
        opened
            .document_mut()
            .graph
            .replace_inputs(
                91,
                "a",
                &[expected[0], expected[2], expected[3]],
                &reordered
            )
            .unwrap()
    );
    let saved = opened.document().clone();
    let exact_wires = saved.graph.wires().to_vec();
    opened.save().unwrap();
    assert_eq!(
        fs::read(
            dir.0
                .join(".nodes-backups")
                .join("複数接続.morph")
                .join("previous.morph")
        )
        .unwrap(),
        NATIVE_V2
    );
    opened.reload().unwrap();
    assert_eq!(opened.document(), &saved);
    assert_eq!(opened.document().graph.wires(), exact_wires.as_slice());
    assert_eq!(
        opened.document().graph.incoming(91, "a").unwrap(),
        reordered
    );
    assert_eq!(
        opened.document().graph.incoming(12, "a").unwrap(),
        [endpoint(POINT, 2)]
    );
    assert_eq!(
        NativePortProject::load(&path).unwrap().encode().unwrap(),
        fs::read(&path).unwrap()
    );
}

#[test]
fn rejected_future_unknown_and_ambiguous_data_never_replace_document_or_file() {
    let dir = Scratch::new();
    let path = dir.0.join("active.morph");
    fs::write(&path, NATIVE_V2).unwrap();
    let mut opened = NativePortFile::open(&path).unwrap();
    let original = opened.document().clone();
    let valid = std::str::from_utf8(NATIVE_V2).unwrap();
    let bad = [
        valid.replacen("\"schema_version\": 2", "\"schema_version\": 99", 1),
        valid.replacen(
            "\"format\": \"nodes-port-graph\"",
            "\"format\": \"other\"",
            1,
        ),
        valid.replacen(
            "\"wires\": [",
            "\"future_field\": {\"keep\": [1, 2]}, \"wires\": [",
            1,
        ),
        valid.replacen(
            "\"preview\": true",
            "\"future_node_field\": 7, \"preview\": true",
            1,
        ),
        valid.replacen("\"kind\": \"point\"", "\"kind\": \"future_node\"", 1),
        valid.replacen("\"port\": 3", "\"port\": 999", 1),
        valid.replacen("\"x\": 2", "\"x\": 2, \"\\u0078\": 99", 1),
        valid.trim_end().trim_end_matches('}').to_owned(),
    ];
    for bytes in bad {
        assert_ne!(bytes, valid);
        fs::write(&path, &bytes).unwrap();
        assert!(NativePortFile::open(&path).is_err());
        assert!(opened.reload().is_err());
        assert_eq!(opened.document(), &original);
        assert!(opened.save().is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes.as_bytes());
    }
    assert!(!dir.0.join(".nodes-backups").exists());
}

#[test]
fn unwired_dynamic_outputs_and_unsafe_exports_fail_without_data_loss() {
    let dir = Scratch::new();
    let path = dir.0.join("native.morph");
    let legacy = dir.0.join("legacy.morph");
    let copy = dir.0.join("existing.morph");
    fs::write(&path, NATIVE_V2).unwrap();
    fs::write(&copy, b"do not overwrite").unwrap();
    let mut opened = NativePortFile::open(&path).unwrap();
    assert!(save_copy(&copy, opened.document()).is_err());
    assert_eq!(fs::read(&copy).unwrap(), b"do not overwrite");
    assert!(save_legacy_copy(&legacy, opened.document()).is_err());
    assert!(!legacy.exists());
    opened
        .document_mut()
        .graph
        .declare_outputs(
            POINT,
            &[OutputPort {
                id: u32::MAX,
                label: "Extra",
                kind: DataType::Number,
            }],
        )
        .unwrap();
    assert!(opened.document().encode().is_err());
    assert!(opened.save().is_err());
    assert_eq!(fs::read(&path).unwrap(), NATIVE_V2);
    assert!(!dir.0.join(".nodes-backups").exists());
}

#[test]
fn primary_only_fanin_is_also_not_representable_in_v1() {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Number, [0.0, 0.0]).unwrap();
    let b = graph.add(NodeKind::Number, [0.0, 0.0]).unwrap();
    let target = graph.add(NodeKind::Add, [0.0, 0.0]).unwrap();
    let mut document = NativePortProject::from_legacy(Project::new("primary", graph)).unwrap();
    document
        .graph
        .connect(PortRef::primary(b), target, "a")
        .unwrap();
    document
        .graph
        .connect(PortRef::primary(a), target, "a")
        .unwrap();
    let expected = [PortRef::primary(b), PortRef::primary(a)];
    let reopened = NativePortProject::decode(&document.encode().unwrap()).unwrap();
    assert_eq!(reopened.graph.incoming(target, "a").unwrap(), expected);
    assert!(reopened.to_legacy().is_err());

    let dir = Scratch::new();
    let path = dir.0.join("existing.morph");
    fs::write(&path, V1).unwrap();
    assert!(save_legacy_copy(&path, &reopened).is_err());
    assert_eq!(fs::read(&path).unwrap(), V1);
    // Removing just one source makes this primary-only graph representable.
    document.graph.disconnect(expected[1], target, "a").unwrap();
    let legacy = document.to_legacy().unwrap();
    assert_eq!(legacy.graph.node(target).unwrap().inputs["a"], b);
}
