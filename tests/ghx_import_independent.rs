//! Import-only fixtures; authored archives are independent of the NODES writer.
use nodes::engine::Evaluator;
use nodes::ghx;
use nodes::model::{NodeKind, Value};
use nodes::persistence::{self, Project};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

const GRAPH: &[u8] = include_bytes!("fixtures/ghx-import-independent/mixed-forward-graph.ghx");
const UNKNOWN: &[u8] =
    include_bytes!("fixtures/ghx-import-independent/unknown-ordered-outputs.ghx");
const DANGLING: &[u8] =
    include_bytes!("fixtures/ghx-import-independent/unknown-dangling-output.ghx");
const MISSING: &[u8] = include_bytes!("fixtures/ghx-import-independent/missing-scalar-default.ghx");
const RANGE_A: &[u8] = include_bytes!("fixtures/ghx-import-independent/slider-range-a.ghx");
const RANGE_B: &[u8] = include_bytes!("fixtures/ghx-import-independent/slider-range-b.ghx");

fn guid(n: u32) -> String {
    format!("b0190000-0000-4000-8000-{n:012}")
}

fn assert_values(project: &Project) {
    let graph = &project.graph;
    let evaluation = Evaluator::default().evaluate(graph, &|| false);
    let expected = [
        Value::Point([7., 14., 23.]),
        Value::Number(7.),
        Value::Number(14.),
        Value::Number(23.),
        Value::Number(9.),
        Value::Number(2.),
    ];
    for (node, value) in graph.nodes.iter().zip(&expected) {
        let tree = evaluation.outputs[&node.id].as_ref().unwrap();
        assert_eq!(tree.branches.len(), 1);
        assert_eq!(
            tree.branches.values().flatten().collect::<Vec<_>>(),
            vec![value]
        );
    }
}

#[test]
fn mixed_layout_forward_references_and_noncommutative_graph() {
    let report = ghx::inspect(GRAPH).unwrap();
    assert_eq!(report.source_xml.as_bytes(), GRAPH);
    assert_eq!(report.summary.objects, 6);
    assert_eq!(report.summary.mapped_candidates, 6);
    assert_eq!(report.summary.connections, 9);
    assert_eq!(report.summary.resolved_connections, 9);
    assert_eq!(report.summary.unresolved_connections, 0);
    assert!(report.diagnostics.is_empty());
    let kinds = [
        NodeKind::Point,
        NodeKind::Subtract,
        NodeKind::Multiply,
        NodeKind::Add,
        NodeKind::Number,
        NodeKind::Number,
    ];
    for (index, kind) in kinds.into_iter().enumerate() {
        assert_eq!(report.objects[index].index, index);
        assert_eq!(report.objects[index].candidate_node, Some(kind));
    }
    let endpoints = [
        (1, Some(0), 0, 0, 210),
        (2, Some(0), 0, 1, 310),
        (3, Some(0), 0, 2, 410),
        (4, None, 1, 0, 500),
        (5, None, 1, 1, 600),
        (1, Some(0), 2, 0, 210),
        (5, None, 2, 1, 600),
        (4, None, 3, 0, 500),
        (2, Some(0), 3, 1, 310),
    ];
    for (wire, (source, output, target, input, instance)) in
        report.connections.iter().zip(endpoints)
    {
        assert_eq!(wire.source_object, Some(source));
        assert_eq!(wire.source_port, output);
        assert_eq!(wire.target_object, target);
        assert_eq!(wire.target_port, Some(input));
        assert_eq!(wire.source_guid, guid(instance));
        assert_eq!(wire.source_order, 0);
    }
    let project = ghx::convert(GRAPH).unwrap();
    let nodes = &project.graph.nodes;
    assert_eq!(nodes.len(), 6);
    for (node, kind) in nodes.iter().zip(kinds) {
        assert_eq!(node.kind, kind);
    }
    assert_eq!(nodes[0].inputs["x"], nodes[1].id);
    assert_eq!(nodes[0].inputs["y"], nodes[2].id);
    assert_eq!(nodes[0].inputs["z"], nodes[3].id);
    assert_eq!(nodes[1].inputs["a"], nodes[4].id);
    assert_eq!(nodes[1].inputs["b"], nodes[5].id);
    assert_eq!(nodes[2].inputs["a"], nodes[1].id);
    assert_eq!(nodes[2].inputs["b"], nodes[5].id);
    assert_eq!(nodes[3].inputs["a"], nodes[4].id);
    assert_eq!(nodes[3].inputs["b"], nodes[2].id);
    assert_values(&project);
    let temp = Temp::new();
    let path = temp.0.join("round-trip.morph");
    persistence::save(&path, &project).unwrap();
    let restored = persistence::load(&path).unwrap();
    assert_eq!(restored, project);
    assert_values(&restored);
}

#[test]
fn unknown_name_collision_keeps_distinct_outputs_order_and_missing_endpoint() {
    for (bytes, dangling) in [(UNKNOWN, false), (DANGLING, true)] {
        let report = ghx::inspect(bytes).unwrap();
        assert_eq!(report.source_xml.as_bytes(), bytes);
        assert_eq!(report.summary.objects, 3);
        assert_eq!(report.summary.mapped_candidates, 2);
        assert_eq!(report.summary.unmapped_objects, 1);
        assert_eq!(report.summary.nonzero_library_ids, 1);
        assert_eq!(report.summary.connections, 5);
        assert_eq!(
            report.summary.resolved_connections,
            if dangling { 4 } else { 5 }
        );
        assert_eq!(report.summary.unresolved_connections, usize::from(dangling));
        let unknown = &report.objects[0];
        assert_eq!(unknown.name, "Addition");
        assert_eq!(unknown.component_guid, guid(990));
        assert_eq!(unknown.library_guid, Some(guid(991)));
        assert_eq!(unknown.candidate_node, None);
        assert_eq!(unknown.outputs.len(), 3);
        for (i, port) in unknown.outputs.iter().enumerate() {
            assert_eq!(port.index, Some(i));
            assert_eq!(port.instance_guid, guid(711 + i as u32));
            assert_eq!(port.name, ["X", "Y", "Z"][i]);
        }
        let endpoints = [
            (Some(0), Some(1), 0, 0, 712),
            (Some(2), None, 0, 1, 900),
            (Some(0), Some(0), 0, 2, 711),
            (Some(0), Some(0), 1, 0, 711),
            (
                if dangling { None } else { Some(0) },
                if dangling { None } else { Some(1) },
                2,
                0,
                if dangling { 999 } else { 712 },
            ),
        ];
        for (wire, (source, output, input, order, instance)) in
            report.connections.iter().zip(endpoints)
        {
            assert_eq!(wire.source_object, source);
            assert_eq!(wire.source_port, output);
            assert_eq!(wire.target_object, 1);
            assert_eq!(wire.target_port, Some(input));
            assert_eq!(wire.source_order, order);
            assert_eq!(wire.source_guid, guid(instance));
        }
        assert!(
            report
                .diagnostics
                .iter()
                .any(|d| d.contains("unsupported object #0"))
        );
        assert_eq!(
            report
                .diagnostics
                .iter()
                .any(|d| d.contains("unresolved source")),
            dangling
        );
        let json = serde_json::to_value(&report).unwrap();
        let details = json["objects"][0]["details"].to_string();
        assert!(details.contains("opaque <data> & retained"));
        assert!(details.contains("VendorPayload"));
        assert!(
            ghx::convert(bytes)
                .unwrap_err()
                .contains("unsupported object")
        );
    }
}

#[test]
fn missing_default_is_not_replaced_by_native_default() {
    let report = ghx::inspect(MISSING).unwrap();
    assert_eq!(report.source_xml.as_bytes(), MISSING);
    assert_eq!(report.summary.resolved_connections, 1);
    assert_eq!(report.objects[0].inputs[0].sources, vec![guid(1100)]);
    assert!(report.objects[0].inputs[2].sources.is_empty());
    assert!(report.diagnostics.is_empty());
    assert!(
        ghx::convert(MISSING)
            .unwrap_err()
            .contains("missing explicit scalar default")
    );
}

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let seq = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "nodes-ghx-independent-{}-{stamp}-{seq}",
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

#[test]
fn rejected_import_preserves_valid_destination_and_source() {
    let temp = Temp::new();
    let target = temp.0.join("existing.morph");
    let original = temp.0.join("original.ghx");
    fs::write(&original, GRAPH).unwrap();
    ghx::convert_file(&original, &target).unwrap();
    let before = fs::read(&target).unwrap();
    for (i, bytes) in [UNKNOWN, DANGLING, MISSING].into_iter().enumerate() {
        let source = temp.0.join(format!("reject-{i}.ghx"));
        let json = temp.0.join(format!("inspection-{i}.json"));
        fs::write(&source, bytes).unwrap();
        let (report, conversion) = ghx::prepare_import(&source).unwrap();
        assert_eq!(report.source_xml.as_bytes(), bytes);
        assert!(conversion.is_err());
        ghx::inspect_file(&source, &json).unwrap();
        let archived: serde_json::Value =
            serde_json::from_slice(&fs::read(&json).unwrap()).unwrap();
        assert_eq!(archived["source_xml"].as_str().unwrap().as_bytes(), bytes);
        assert!(ghx::convert_file(&source, &target).is_err());
        assert_eq!(fs::read(&target).unwrap(), before);
        assert_eq!(fs::read(&source).unwrap(), bytes);
    }
    assert_eq!(fs::read(&original).unwrap(), GRAPH);
    assert_values(&persistence::load(&target).unwrap());
}

#[test]
fn gh_binary_extension_is_rejected_before_xml_or_destination_write() {
    let temp = Temp::new();
    let target = temp.0.join("existing.morph");
    persistence::save(&target, &ghx::convert(GRAPH).unwrap()).unwrap();
    let before = fs::read(&target).unwrap();
    let report = temp.0.join("existing.json");
    fs::write(&report, b"sentinel").unwrap();
    // Not a valid GH archive: verifies extension policy, not a binary decoder.
    for (i, bytes) in [b"\x00\x01\x02\xff".as_slice(), GRAPH]
        .into_iter()
        .enumerate()
    {
        let source = temp.0.join(format!("probe-{i}.gh"));
        fs::write(&source, bytes).unwrap();
        assert!(
            ghx::convert_path(&source)
                .unwrap_err()
                .contains("only .ghx")
        );
        assert!(
            ghx::convert_file(&source, &target)
                .unwrap_err()
                .contains("only .ghx")
        );
        assert!(
            ghx::inspect_file(&source, &report)
                .unwrap_err()
                .contains("only .ghx")
        );
        assert_eq!(fs::read(&target).unwrap(), before);
        assert_eq!(fs::read(&report).unwrap(), b"sentinel");
        assert_eq!(fs::read(&source).unwrap(), bytes);
    }
}

// Reproducer of a CURRENT limitation, deliberately separate from parity assertions.
// If slider metadata is preserved or conversion becomes strict, revise this test.
#[test]
fn reproducer_distinct_slider_metadata_collapses_to_same_native_project() {
    let first = ghx::inspect(RANGE_A).unwrap();
    let second = ghx::inspect(RANGE_B).unwrap();
    assert_eq!(first.objects[0].slider_value, Some(5.));
    assert_eq!(second.objects[0].slider_value, Some(5.));
    assert_ne!(first.source_xml, second.source_xml);
    assert!(first.source_xml.contains("<item name=\"Min\">-4</item>"));
    assert!(second.source_xml.contains("<item name=\"Max\">100</item>"));
    let first_native = ghx::convert(RANGE_A).unwrap();
    let second_native = ghx::convert(RANGE_B).unwrap();
    assert_eq!(first_native.graph.nodes[0].params["value"], 5.);
    assert_eq!(
        first_native, second_native,
        "current metadata-loss reproducer"
    );
}
