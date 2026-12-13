use nodes::model::{DataType, Tree, Value};
use nodes::multi_port::{
    PRIMARY_PORT, PortEvaluator, PortProject, PortRef, Wire, X_PORT, Y_PORT, Z_PORT,
    declared_outputs,
};
use nodes::persistence::ports::{PortFile, save_copy};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

const LEGACY: &[u8] = include_bytes!("fixtures/morph_1045_v1.morph");
const TAGGED: &[u8] = include_bytes!("fixtures/morph_1045_ordered_ports.morph");
static NEXT: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "nodes-port-codec-{}-{}",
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

fn assert_duplicate_error(result: Result<PortProject, String>) {
    assert!(result.unwrap_err().contains("duplicate JSON object member"));
}

#[test]
fn sparse_xyz_fanout_and_authored_wire_order_survive_all_readers() {
    let dir = Scratch::new();
    let source = dir.0.join("source.morph");
    let copy = dir.0.join("copy.morph");
    fs::write(&source, TAGGED).unwrap();
    let original = PortProject::decode(TAGGED).unwrap();
    let expected = [(Z_PORT, 91), (X_PORT, 12), (Z_PORT, 83)].map(|(port, to)| Wire {
        from: PortRef { node: 40, port },
        to,
        input: "a".into(),
    });
    assert_eq!(original.wires.as_slice(), expected.as_slice());
    save_copy(&copy, &original).unwrap();
    for read in [
        PortProject::load(&copy).unwrap(),
        PortProject::load_tagged(&copy).unwrap(),
        PortProject::decode(&fs::read(&copy).unwrap()).unwrap(),
        PortFile::open(&copy).unwrap().document().clone(),
    ] {
        assert_eq!(read, original);
        assert_eq!(read.wires.as_slice(), expected.as_slice());
        let ports = declared_outputs(read.project.graph.node(40).unwrap().kind);
        let actual: Vec<_> = ports.iter().map(|p| (p.id, p.label, p.kind)).collect();
        assert_eq!(
            actual,
            vec![
                (PRIMARY_PORT, "Result", DataType::Point),
                (X_PORT, "X", DataType::Number),
                (Y_PORT, "Y", DataType::Number),
                (Z_PORT, "Z", DataType::Number),
            ]
        );
        let evaluated = PortEvaluator::default()
            .evaluate(&read, &[], &|| false)
            .unwrap();
        for (id, expected_value) in [(91, 219.), (12, 102.), (83, 29.)] {
            let value = evaluated.outputs[&PortRef::primary(id)].as_ref().unwrap();
            assert_eq!(value, &Tree::single(Value::Number(expected_value)));
        }
        assert!(read.to_legacy().is_err());
    }
    assert_eq!(fs::read(&source).unwrap(), TAGGED);
}

#[test]
fn ambiguous_tagged_maps_reject_in_every_reader_without_modifying_bytes() {
    let dir = Scratch::new();
    let path = dir.0.join("ambiguous.morph");
    let valid = std::str::from_utf8(TAGGED).unwrap();
    let ambiguous = valid.replacen("\"x\": 2", "\"x\": 2, \"\\u0078\": 999", 1);
    assert_ne!(ambiguous, valid);
    fs::write(&path, &ambiguous).unwrap();
    assert_duplicate_error(PortProject::decode(ambiguous.as_bytes()));
    assert_duplicate_error(PortProject::load(&path));
    assert_duplicate_error(PortProject::load_tagged(&path));
    assert!(
        PortFile::open(&path)
            .unwrap_err()
            .contains("duplicate JSON object member")
    );
    assert_eq!(fs::read(&path).unwrap(), ambiguous.as_bytes());
}

#[test]
fn legacy_migration_rejects_duplicate_parameters_and_retains_valid_source() {
    let dir = Scratch::new();
    let path = dir.0.join("legacy.morph");
    let valid = std::str::from_utf8(LEGACY).unwrap();
    let ambiguous = valid.replacen(
        "\"height\": 104.0",
        "\"height\": 104.0, \"height\": 105.0",
        1,
    );
    assert_ne!(ambiguous, valid);
    fs::write(&path, &ambiguous).unwrap();
    assert_duplicate_error(PortProject::decode(ambiguous.as_bytes()));
    assert_duplicate_error(PortProject::load(&path));
    assert_eq!(fs::read(&path).unwrap(), ambiguous.as_bytes());

    fs::write(&path, LEGACY).unwrap();
    let migrated = PortProject::load(&path).unwrap();
    assert!(
        migrated
            .wires
            .iter()
            .all(|wire| wire.from.port == PRIMARY_PORT)
    );
    assert_eq!(
        PortProject::decode(&migrated.encode().unwrap()).unwrap(),
        migrated
    );
    assert!(PortProject::load_tagged(&path).is_err());
    assert_eq!(fs::read(&path).unwrap(), LEGACY);
}

#[test]
fn ambiguous_baked_branch_cannot_replace_a_tagged_session() {
    use nodes::model::{Graph, NodeKind};
    use nodes::multi_port::session::PortSession;
    use nodes::persistence::Project;
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
    let sink = graph.add(NodeKind::Reroute, [300., 0.]).unwrap();
    let tree = Tree {
        branches: [
            (vec![2, 3], vec![Value::Point([11., -5., 27.])]),
            (vec![5], vec![]),
        ]
        .into(),
    };
    graph.bake_node(point, &tree).unwrap();
    let y = PortRef {
        node: point,
        port: Y_PORT,
    };
    let mut doc = PortProject::from_legacy(Project::new("固定した枝", graph)).unwrap();
    doc.connect(y, sink, "value").unwrap();
    let original = doc.encode().unwrap();
    let mut session = PortSession::open_tagged(&original).unwrap();
    session.disconnect_output(&session.lease(), y).unwrap();
    assert!(session.undo().unwrap());
    let lease = session.lease();

    // Baked data deserializes through a JSON object before its typed shape
    // is checked. A repeated member would otherwise replace the path in place.
    let raw = std::str::from_utf8(&original).unwrap();
    let bad = raw.replacen(r#""path":[2,3]"#, r#""path":[2,3],"\u0070ath":[7]"#, 1);
    assert_ne!(bad, raw);
    assert_duplicate_error(PortProject::decode(bad.as_bytes()));
    assert!(PortSession::open_tagged(bad.as_bytes()).is_err());
    assert!(session.reopen_tagged(bad.as_bytes()).is_err());
    assert!(session.lease_is_current(&lease));
    assert_eq!(session.encoded(), original);
    assert!(session.can_redo());
    assert!(session.redo().unwrap());
    assert!(session.document().wires.is_empty());
}
