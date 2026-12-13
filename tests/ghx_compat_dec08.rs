//! Original, synthetic GHX fixtures; inspect and convert are separate contracts.
use nodes::engine::Evaluator;
use nodes::ghx;
use nodes::model::{NodeKind, Value};
use nodes::persistence;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const LEGACY: &[u8] = include_bytes!("fixtures/ghx-compat-dec08/legacy-chain.ghx");
const OPAQUE: &[u8] = include_bytes!("fixtures/ghx-compat-dec08/opaque-endpoints.ghx");
const MISSING: &[u8] = include_bytes!("fixtures/ghx-compat-dec08/missing-scalar.ghx");

fn guid(n: u64) -> String {
    format!("d08c0000-0000-4000-8000-{n:012x}")
}

#[test]
fn nested_legacy_chain_uses_indices_not_xml_order_or_display_names() {
    let report = ghx::inspect(LEGACY).unwrap();
    assert_eq!(report.source_xml.as_bytes(), LEGACY);
    assert_eq!(report.summary.objects, 6);
    assert_eq!(report.summary.mapped_candidates, 6);
    assert_eq!(report.summary.connections, 7);
    assert_eq!(report.summary.resolved_connections, 7);
    assert!(report.diagnostics.is_empty());

    let kinds = [
        NodeKind::Number,
        NodeKind::Number,
        NodeKind::Number,
        NodeKind::Subtract,
        NodeKind::Multiply,
        NodeKind::Point,
    ];
    for (i, (object, kind)) in report.objects.iter().zip(kinds).enumerate() {
        assert_eq!(object.index, i);
        assert_eq!(object.instance_guid, guid(i as u64 + 1));
        assert_eq!(object.candidate_node, Some(kind));
    }
    let endpoints: Vec<_> = report
        .connections
        .iter()
        .map(|w| {
            (
                w.source_object,
                w.source_port,
                w.target_object,
                w.target_port,
            )
        })
        .collect();
    assert_eq!(
        endpoints,
        vec![
            (Some(1), None, 3, Some(0)),
            (Some(0), None, 3, Some(1)),
            (Some(3), Some(0), 4, Some(0)),
            (Some(2), None, 4, Some(1)),
            (Some(4), Some(0), 5, Some(0)),
            (Some(0), None, 5, Some(1)),
            (Some(1), None, 5, Some(2)),
        ]
    );
    assert!(report.connections.iter().all(|w| w.source_order == 0));
    assert_eq!(report.objects[0].slider_value, Some(-2.5));
    assert_eq!(report.objects[0].nickname, "Negative");
    assert_eq!(report.objects[3].preview, Some(false));
    assert_eq!(report.objects[4].outputs[0].instance_guid, guid(52));

    let project = ghx::convert(LEGACY).unwrap();
    let nodes = &project.graph.nodes;
    assert_eq!(nodes.len(), 6);
    assert_eq!(nodes[0].name, "Negative");
    assert_eq!(nodes[0].position, [10.0, 40.0]);
    assert!(!nodes[3].preview);
    for (node, kind) in nodes.iter().zip(kinds) {
        assert_eq!(node.kind, kind);
    }
    assert_eq!(nodes[3].inputs["a"], nodes[1].id);
    assert_eq!(nodes[3].inputs["b"], nodes[0].id);
    assert_eq!(nodes[4].inputs["a"], nodes[3].id);
    assert_eq!(nodes[4].inputs["b"], nodes[2].id);
    assert_eq!(nodes[5].inputs["x"], nodes[4].id);
    assert_eq!(nodes[5].inputs["y"], nodes[0].id);
    assert_eq!(nodes[5].inputs["z"], nodes[1].id);
    let result = Evaluator::default().evaluate(&project.graph, &|| false);
    for (index, expected) in [
        (0, Value::Number(-2.5)),
        (1, Value::Number(4.0)),
        (2, Value::Number(3.0)),
        (3, Value::Number(6.5)),
        (4, Value::Number(19.5)),
        (5, Value::Point([19.5, -2.5, 4.0])),
    ] {
        let tree = result.outputs[&nodes[index].id].as_ref().unwrap();
        assert_eq!(tree.branches.len(), 1);
        assert_eq!(
            tree.branches.values().flatten().collect::<Vec<_>>(),
            vec![&expected]
        );
    }
}

#[test]
fn opaque_component_is_not_mapped_by_name_and_missing_sources_keep_their_slots() {
    let report = ghx::inspect(OPAQUE).unwrap();
    assert_eq!(report.source_xml.as_bytes(), OPAQUE);
    assert_eq!(report.summary.objects, 3);
    assert_eq!(report.summary.mapped_candidates, 2);
    assert_eq!(report.summary.unmapped_objects, 1);
    assert_eq!(report.summary.nonzero_library_ids, 1);
    assert_eq!(report.summary.connections, 6);
    assert_eq!(report.summary.resolved_connections, 4);
    assert_eq!(report.summary.unresolved_connections, 2);

    let opaque = &report.objects[1];
    assert_eq!(opaque.name, "Addition");
    assert_eq!(opaque.candidate_node, None);
    assert_eq!(opaque.library_guid, Some(guid(901)));
    assert_eq!(opaque.nickname, "Opaque & inert");
    assert_eq!(
        opaque.panel_text.as_deref(),
        Some("Never execute: <script>opaque & inert</script>")
    );
    assert_eq!(opaque.outputs.len(), 3);
    for (i, id) in [121, 123, 122].into_iter().enumerate() {
        assert_eq!(opaque.outputs[i].index, Some(i));
        assert_eq!(opaque.outputs[i].instance_guid, guid(id));
    }
    assert_eq!(report.objects[2].candidate_node, Some(NodeKind::Add));
    let expected = [
        (11, Some(0), None, 1, Some(0), 0),
        (122, Some(1), Some(2), 2, Some(0), 0),
        (999, None, None, 2, Some(0), 1),
        (120, None, None, 2, Some(0), 2),
        (121, Some(1), Some(0), 2, Some(0), 3),
        (123, Some(1), Some(1), 2, Some(1), 0),
    ];
    for (wire, (id, source, source_port, target, target_port, order)) in
        report.connections.iter().zip(expected)
    {
        assert_eq!(wire.source_guid, guid(id));
        assert_eq!(wire.source_object, source);
        assert_eq!(wire.source_port, source_port);
        assert_eq!(wire.target_object, target);
        assert_eq!(wire.target_port, target_port);
        assert_eq!(wire.source_order, order);
    }
    assert!(
        report
            .diagnostics
            .iter()
            .any(|s| s.contains("unsupported object"))
    );
    for id in [999, 120] {
        assert!(report.diagnostics.iter().any(|s| s.contains(&guid(id))));
    }
    assert!(ghx::convert(OPAQUE).is_err());
}

#[test]
fn mapped_component_with_missing_default_is_not_a_successful_conversion() {
    let report = ghx::inspect(MISSING).unwrap();
    assert_eq!(report.source_xml.as_bytes(), MISSING);
    assert_eq!(report.summary.mapped_candidates, 2);
    assert_eq!(report.summary.resolved_connections, 1);
    assert!(report.diagnostics.is_empty());
    assert!(report.objects[1].inputs[1].sources.is_empty());
    assert!(matches!(
        ghx::convert(MISSING),
        Err(message) if message.contains("missing explicit scalar default")
    ));
}

static NEXT: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nodes-ghx-compat-{}-{stamp}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn file_boundary_preserves_existing_destination_and_rejects_gh_binary_path() {
    let temp = TempDir::new();
    let input = temp.0.join("legacy.ghx");
    let output = temp.0.join("existing.morph");
    let report_path = temp.0.join("report.json");
    fs::write(&input, LEGACY).unwrap();
    ghx::convert_file(&input, &output).unwrap();
    let native = persistence::load(&output).unwrap();
    assert_eq!(native.graph, ghx::convert(LEGACY).unwrap().graph);
    let saved = fs::read(&output).unwrap();
    assert_eq!(fs::read(&input).unwrap(), LEGACY);
    for bytes in [OPAQUE, MISSING] {
        fs::write(&input, bytes).unwrap();
        ghx::inspect_file(&input, &report_path).unwrap();
        let report: serde_json::Value =
            serde_json::from_slice(&fs::read(&report_path).unwrap()).unwrap();
        assert_eq!(report["source_xml"].as_str().unwrap().as_bytes(), bytes);
        assert!(ghx::convert_file(&input, &output).is_err());
        assert_eq!(fs::read(&output).unwrap(), saved);
        assert_eq!(fs::read(&input).unwrap(), bytes);
    }
    // These are negative controls, NOT genuine GH_IO binary archives.
    let binary_path = temp.0.join("unsupported.gh");
    fs::write(&binary_path, LEGACY).unwrap();
    assert!(matches!(
        ghx::convert_path(&binary_path),
        Err(message) if message.contains("only .ghx is supported")
    ));
    assert!(ghx::convert_file(&binary_path, &output).is_err());
    assert_eq!(fs::read(&output).unwrap(), saved);

    fs::write(&input, b"\0\xffnot a GH archive").unwrap();
    let prior_report = fs::read(&report_path).unwrap();
    assert!(ghx::inspect_file(&input, &report_path).is_err());
    assert_eq!(fs::read(&report_path).unwrap(), prior_report);
    assert!(ghx::convert_file(&input, &output).is_err());
    assert_eq!(fs::read(&output).unwrap(), saved);
}
