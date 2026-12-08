//! Independent, synthetic GHX import fixtures; no Rhino or proprietary SDK required.
use nodes::engine::Evaluator;
use nodes::ghx;
use nodes::model::{Graph, NodeKind, Value};
use nodes::persistence;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const CHAIN: &[u8] = include_bytes!("fixtures/ghx-import-audit/scalar-chain-reordered.ghx");
const FANIN: &[u8] = include_bytes!("fixtures/ghx-import-audit/fanin-indexed.ghx");
const REVERSED: &[u8] = include_bytes!("fixtures/ghx-import-audit/fanin-reversed.ghx");
const UNKNOWN: &[u8] = include_bytes!("fixtures/ghx-import-audit/unknown-dual-missing-source.ghx");
const NO_DEFAULT: &[u8] = include_bytes!("fixtures/ghx-import-audit/missing-default.ghx");
const NO_PIVOT: &[u8] = include_bytes!("fixtures/ghx-import-audit/missing-pivot.ghx");
const REAL_GH: &[u8] = include_bytes!("fixtures/ghx-import-audit/external/sum.gh");

fn numbers(graph: &Graph, node_index: usize, expected: &[f64]) {
    let evaluation = Evaluator::default().evaluate(graph, &|| false);
    let values: Vec<_> = evaluation.outputs[&graph.nodes[node_index].id]
        .as_ref()
        .unwrap()
        .branches
        .values()
        .flatten()
        .cloned()
        .collect();
    let expected: Vec<_> = expected.iter().copied().map(Value::Number).collect();
    assert_eq!(values, expected);
}

#[test]
fn legacy_scalar_chain_uses_indices_and_output_guids_not_xml_order() {
    let report = ghx::inspect(CHAIN).unwrap();
    assert_eq!(report.source_xml.as_bytes(), CHAIN);
    assert_eq!(report.summary.objects, 4);
    assert_eq!(report.summary.mapped_candidates, 4);
    assert_eq!(report.summary.resolved_connections, 4);
    assert!(report.diagnostics.is_empty());
    assert_eq!(
        report
            .objects
            .iter()
            .map(|object| object.candidate_node)
            .collect::<Vec<_>>(),
        [
            Some(NodeKind::Number),
            Some(NodeKind::Number),
            Some(NodeKind::Subtract),
            Some(NodeKind::Multiply),
        ]
    );
    let edges: Vec<_> = report
        .connections
        .iter()
        .map(|wire| {
            (
                wire.source_object,
                wire.source_port,
                wire.target_object,
                wire.target_port,
                wire.source_order,
            )
        })
        .collect();
    assert_eq!(
        edges,
        [
            (Some(0), None, 2, Some(0), 0),
            (Some(1), None, 2, Some(1), 0),
            (Some(2), Some(0), 3, Some(0), 0),
            (Some(1), None, 3, Some(1), 0),
        ]
    );
    assert_eq!(report.objects[0].slider_value, Some(7.25));
    assert_eq!(report.objects[1].slider_value, Some(2.5));
    assert_eq!(
        report.connections[2].source_guid,
        report.objects[2].outputs[0].instance_guid
    );

    let project = ghx::convert(CHAIN).unwrap();
    let nodes = &project.graph.nodes;
    assert_eq!(nodes.len(), 4);
    assert_eq!(nodes[2].inputs["a"], nodes[0].id);
    assert_eq!(nodes[2].inputs["b"], nodes[1].id);
    assert_eq!(nodes[3].inputs["a"], nodes[2].id);
    assert_eq!(nodes[3].inputs["b"], nodes[1].id);
    numbers(&project.graph, 2, &[4.75]);
    numbers(&project.graph, 3, &[11.875]);
}

#[test]
fn modern_fanin_obeys_source_indices_even_when_items_are_physically_reversed() {
    for (bytes, first, second, expected) in [
        (FANIN, 0, 1, [13.0, 17.0]),
        (REVERSED, 1, 0, [17.0, 13.0]),
    ] {
        let report = ghx::inspect(bytes).unwrap();
        assert_eq!(report.source_xml.as_bytes(), bytes);
        assert_eq!(report.summary.connections, 3);
        assert_eq!(report.summary.resolved_connections, 3);
        assert!(report.diagnostics.is_empty());
        assert_eq!(
            report.objects[3].inputs[0].sources,
            [
                report.objects[first].instance_guid.clone(),
                report.objects[second].instance_guid.clone(),
            ]
        );
        assert_eq!(report.connections[0].source_object, Some(first));
        assert_eq!(report.connections[0].source_order, 0);
        assert_eq!(report.connections[1].source_object, Some(second));
        assert_eq!(report.connections[1].source_order, 1);
        assert_eq!(report.connections[2].target_port, Some(1));

        let project = ghx::convert(bytes).unwrap();
        let nodes = &project.graph.nodes;
        assert_eq!(nodes.len(), 5);
        assert_eq!(nodes[4].kind, NodeKind::MergeTree);
        assert_eq!(nodes[4].inputs["a"], nodes[first].id);
        assert_eq!(nodes[4].inputs["b"], nodes[second].id);
        assert_eq!(nodes[3].inputs["a"], nodes[4].id);
        assert_eq!(nodes[3].inputs["b"], nodes[2].id);
        numbers(&project.graph, 3, &expected);
    }
}

#[test]
fn unknown_multi_output_component_retains_both_lanes_and_the_dangling_source() {
    let report = ghx::inspect(UNKNOWN).unwrap();
    assert_eq!(report.source_xml.as_bytes(), UNKNOWN);
    assert_eq!(report.summary.objects, 3);
    assert_eq!(report.summary.mapped_candidates, 2);
    assert_eq!(report.summary.unmapped_objects, 1);
    assert_eq!(report.summary.nonzero_library_ids, 1);
    assert_eq!(report.summary.connections, 4);
    assert_eq!(report.summary.resolved_connections, 3);
    assert_eq!(report.summary.unresolved_connections, 1);
    let opaque = &report.objects[1];
    // A name matching a standard component does not grant type compatibility.
    assert_eq!(opaque.name, "Addition");
    assert_eq!(opaque.candidate_node, None);
    assert_eq!(opaque.outputs.len(), 2);
    assert_eq!(opaque.outputs[0].name, "First");
    assert_eq!(opaque.outputs[1].name, "Second");
    let first_output = &opaque.outputs[0];
    let second_output = &opaque.outputs[1];
    assert_ne!(first_output.instance_guid, second_output.instance_guid);

    let first = &report.connections[1];
    let second = &report.connections[2];
    let first_endpoint = (first.source_object, first.source_port);
    let second_endpoint = (second.source_object, second.source_port);
    assert_eq!(first_endpoint, (Some(1), Some(1)));
    assert_eq!(second_endpoint, (Some(1), Some(0)));
    assert_eq!(first.source_guid, opaque.outputs[1].instance_guid);
    assert_eq!(second.source_guid, opaque.outputs[0].instance_guid);
    assert_eq!((first.target_port, first.source_order), (Some(0), 0));
    assert_eq!((second.target_port, second.source_order), (Some(0), 1));
    let missing = &report.connections[3];
    assert_eq!((missing.source_object, missing.source_port), (None, None));
    assert_eq!(missing.target_object, 2);
    assert_eq!(missing.target_port, Some(1));
    assert_eq!(missing.source_guid, "f1a00000-3e07-4f1c-9000-0000000003e7");
    assert!(
        report
            .diagnostics
            .iter()
            .any(|s| s.contains("unsupported object #1"))
    );
    assert!(
        report
            .diagnostics
            .iter()
            .any(|s| s.contains("unresolved source"))
    );
    assert!(ghx::convert(UNKNOWN).is_err());
}

#[test]
fn mapped_candidates_are_not_success_when_required_information_is_missing() {
    for (bytes, reason) in [
        (NO_DEFAULT, "missing explicit scalar default"),
        (NO_PIVOT, "missing object pivot"),
    ] {
        let report = ghx::inspect(bytes).unwrap();
        assert_eq!(report.source_xml.as_bytes(), bytes);
        assert_eq!(report.summary.mapped_candidates, 2);
        assert!(report.diagnostics.is_empty());
        let error = ghx::convert(bytes).unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
}

static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sequence = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nodes-ghx-import-{}-{stamp}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn refusal_keeps_destination(input: &Path, destination: &Path, original: &[u8]) {
    let sentinel = b"existing project; never overwrite on refusal";
    fs::write(destination, sentinel).unwrap();
    assert!(ghx::convert_file(input, destination).is_err());
    assert_eq!(fs::read(destination).unwrap(), sentinel);
    assert_eq!(fs::read(input).unwrap(), original);
}

#[test]
fn file_import_round_trip_and_failure_are_non_destructive() {
    let temp = Temp::new();
    let input = temp.path("chain.ghx");
    let destination = temp.path("project.morph");
    let report_path = temp.path("inspection.json");
    fs::write(&input, CHAIN).unwrap();
    ghx::inspect_file(&input, &report_path).unwrap();
    let report_bytes = fs::read(report_path).unwrap();
    let report: serde_json::Value = serde_json::from_slice(&report_bytes).unwrap();
    assert_eq!(report["source_xml"], std::str::from_utf8(CHAIN).unwrap());
    ghx::convert_file(&input, &destination).unwrap();
    let project = persistence::load(&destination).unwrap();
    assert_eq!(project.graph, ghx::convert(CHAIN).unwrap().graph);
    numbers(&project.graph, 3, &[11.875]);
    assert_eq!(fs::read(&input).unwrap(), CHAIN);

    for bytes in [UNKNOWN, NO_DEFAULT, NO_PIVOT] {
        fs::write(&input, bytes).unwrap();
        let (inspection, conversion) = ghx::prepare_import(&input).unwrap();
        assert_eq!(inspection.source_xml.as_bytes(), bytes);
        assert!(conversion.is_err());
        refusal_keeps_destination(&input, &destination, bytes);
    }
}

#[test]
fn gh_binary_extension_is_refused_before_inspection_or_conversion() {
    let temp = Temp::new();
    let destination = temp.path("project.morph");
    let report = temp.path("inspection.json");
    // A licensed upstream sample plus two deliberate invalid-format probes.
    // Only the extension refusal is tested, not binary archive validity or evaluation.
    assert_eq!(REAL_GH.len(), 3275);
    for (name, bytes) in [
        ("sum.gh", REAL_GH),
        ("renamed.gh", CHAIN),
        ("opaque.GH", &[0, 255, 1, 128][..]),
    ] {
        let input = temp.path(name);
        fs::write(&input, bytes).unwrap();
        fs::write(&report, b"existing report").unwrap();
        let error = ghx::inspect_file(&input, &report).unwrap_err();
        assert!(error.contains("only .ghx is supported"), "{error}");
        assert_eq!(fs::read(&report).unwrap(), b"existing report");
        let error = ghx::convert_path(&input).unwrap_err();
        assert!(error.contains("only .ghx is supported"), "{error}");
        refusal_keeps_destination(&input, &destination, bytes);
    }
}
