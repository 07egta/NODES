use nodes::model::{DataType, Graph, NodeKind};
use nodes::morph_inspection::{DiagnosticKind, MAX_DIAGNOSTICS, MorphInspection};
use nodes::multi_port::{PortProject, PortRef, X_PORT, Y_PORT, Z_PORT, declared_outputs};
use nodes::persistence::{self, MAX_PROJECT_BYTES, Project};
use serde_json::{Value, json};

const OLD: &[u8] = include_bytes!("../examples/01.morph");
const UNKNOWN: &[u8] = include_bytes!("fixtures/morph_1045_unknown_v2.morph");

#[test]
fn historical_stock_project_survives_strict_migration_and_downgrade() {
    let old = persistence::decode_project(OLD).unwrap();
    let inspection = MorphInspection::from_bytes(OLD).unwrap();
    assert_eq!(inspection.source_bytes(), OLD);
    assert!(inspection.diagnostics().is_empty());
    let ports = inspection.into_document().unwrap();
    let reloaded = PortProject::decode(&ports.encode().unwrap()).unwrap();
    let legacy = reloaded.to_legacy().unwrap();
    assert_eq!(legacy, old);
    assert!(persistence::same_parameter_bits(&legacy.graph, &old.graph));
}

#[test]
fn known_tagged_outputs_keep_ids_wire_order_and_declared_types() {
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let a = graph.add(NodeKind::Add, [300., 0.]).unwrap();
    let b = graph.add(NodeKind::Add, [300., 300.]).unwrap();
    let mut port_project = PortProject::from_legacy(Project::new("XYZ", graph)).unwrap();
    for (port, target, input) in [(Z_PORT, b, "b"), (X_PORT, a, "a"), (Y_PORT, b, "a")] {
        port_project
            .connect(PortRef { node: point, port }, target, input)
            .unwrap();
    }
    let bytes = port_project.encode().unwrap();
    let inspection = MorphInspection::from_bytes(&bytes).unwrap();
    assert_eq!(inspection.source_bytes(), bytes);
    let decoded = inspection.document().unwrap();
    assert_eq!(decoded.wires, port_project.wires);
    assert_eq!(decoded.wires[0].from.port, Z_PORT);
    assert_eq!(decoded.wires[1].from.port, X_PORT);
    assert_eq!(decoded.wires[2].from.port, Y_PORT);
    let known = declared_outputs(decoded.project.graph.node(point).unwrap().kind);
    for (id, label) in [(X_PORT, "X"), (Y_PORT, "Y"), (Z_PORT, "Z")] {
        let output = known.iter().find(|p| p.id == id).unwrap();
        assert_eq!((output.label, output.kind), (label, DataType::Number));
    }
    assert!(decoded.to_legacy().is_err());
}

#[test]
fn unknown_fixture_is_inert_and_preserves_every_original_byte() {
    let inspection = MorphInspection::from_bytes(UNKNOWN).unwrap();
    assert!(inspection.document().is_err());
    assert_eq!(inspection.source_bytes(), UNKNOWN);
    let expected = [
        (
            DiagnosticKind::UnknownNodeKind,
            "/project/graph/nodes/2/kind",
        ),
        (DiagnosticKind::OrderedFanInUnsupported, "/wires/1"),
        (DiagnosticKind::UnknownOutputPort, "/wires/2/from/port"),
        (DiagnosticKind::UnknownInputPort, "/wires/3/input"),
        (DiagnosticKind::UnknownSourceNode, "/wires/4/from/node"),
        (DiagnosticKind::UnknownTargetNode, "/wires/5/to"),
        (DiagnosticKind::DuplicateWire, "/wires/6"),
    ];
    for (kind, location) in expected {
        assert!(
            inspection
                .diagnostics()
                .iter()
                .any(|d| d.kind == kind && d.location == location),
            "{kind:?} {location}"
        );
    }
    assert!(!inspection.diagnostics_truncated());
    assert!(inspection.into_document().is_err());
}

#[test]
fn nested_legacy_unknown_node_is_located_without_rewriting() {
    let mut value: Value = serde_json::from_slice(OLD).unwrap();
    let mut inner = value["graph"].clone();
    inner["nodes"][0]["kind"] = json!("missing_extension");
    value["graph"]["clusters"] = json!([{
        "id": 9,
        "name": "old cluster",
        "graph": inner,
        "inputs": [],
        "output": 2
    }]);
    let bytes = serde_json::to_vec_pretty(&value).unwrap();
    let inspection = MorphInspection::from_bytes(&bytes).unwrap();
    assert!(inspection.document().is_err());
    assert_eq!(inspection.source_bytes(), bytes);
    assert!(inspection.diagnostics().iter().any(|d| {
        d.kind == DiagnosticKind::UnknownNodeKind
            && d.location == "/graph/clusters/0/graph/nodes/0/kind"
    }));
}

#[test]
fn future_version_duplicate_fields_and_corruption_never_become_editable() {
    let future = br#"{"schema_version":999,"format":"future","project":{}}"#;
    let inspection = MorphInspection::from_bytes(future).unwrap();
    assert!(inspection.document().is_err());
    assert_eq!(inspection.source_bytes(), future);
    assert_eq!(
        inspection.diagnostics()[0].kind,
        DiagnosticKind::UnsupportedFormat
    );
    let duplicated = String::from_utf8(OLD.to_vec()).unwrap().replacen(
        "\"schema_version\": 1",
        "\"schema_version\": 1, \"schema_version\": 1",
        1,
    );
    let inspection = MorphInspection::from_bytes(duplicated.as_bytes()).unwrap();
    assert!(inspection.document().is_err());
    assert_eq!(inspection.source_bytes(), duplicated.as_bytes());
    assert!(MorphInspection::from_bytes(b"{\"schema_version\":").is_err());
    assert!(MorphInspection::from_bytes(&vec![b' '; MAX_PROJECT_BYTES + 1]).is_err());
}

#[test]
fn diagnostics_are_bounded_and_original_source_is_not_truncated() {
    let mut root: Value = serde_json::from_slice(OLD).unwrap();
    root["graph"]["nodes"] = Value::Array(
        (0..MAX_DIAGNOSTICS + 5)
            .map(|id| json!({"id": id, "kind": "unknown"}))
            .collect(),
    );
    let bytes = serde_json::to_vec(&root).unwrap();
    let inspection = MorphInspection::from_bytes(&bytes).unwrap();
    assert!(inspection.document().is_err());
    assert_eq!(inspection.diagnostics().len(), MAX_DIAGNOSTICS);
    assert!(inspection.diagnostics_truncated());
    assert_eq!(inspection.source_bytes(), bytes);
}

#[test]
fn known_node_fan_in_is_rejected_without_flattening_or_reordering() {
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let sum = graph.add(NodeKind::Add, [300., 0.]).unwrap();
    let project = PortProject::from_legacy(Project::new("fan-in", graph)).unwrap();
    let mut root: Value = serde_json::from_slice(&project.encode().unwrap()).unwrap();
    root["wires"] = json!([
        {"from": {"node": point, "port": Z_PORT}, "to": sum, "input": "a"},
        {"from": {"node": point, "port": X_PORT}, "to": sum, "input": "a"}
    ]);
    let bytes = serde_json::to_vec(&root).unwrap();
    let inspection = MorphInspection::from_bytes(&bytes).unwrap();
    assert!(inspection.document().is_err());
    assert_eq!(inspection.source_bytes(), bytes);
    assert_eq!(inspection.diagnostics().len(), 1);
    assert_eq!(
        inspection.diagnostics()[0].kind,
        DiagnosticKind::OrderedFanInUnsupported
    );
    assert_eq!(inspection.diagnostics()[0].location, "/wires/1");
}

#[test]
fn opening_rejected_file_leaves_original_unchanged() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/morph_1045_unknown_v2.morph");
    let before = std::fs::read(&path).unwrap();
    let inspection = MorphInspection::open(&path).unwrap();
    assert!(inspection.document().is_err());
    assert_eq!(inspection.source_bytes(), before);
    assert_eq!(std::fs::read(path).unwrap(), before);
}
