//! Independent import corpus: inspection, scalar conversion, refusal, and known gaps.
use nodes::engine::Evaluator;
use nodes::ghx;
use nodes::model::{NodeKind, Value};
use nodes::persistence;
use serde_json::Value as Json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const CHAIN: &[u8] = include_bytes!("fixtures/gh-ghx-import-corpus/scalar-chain.ghx");
const FANIN: &[u8] = include_bytes!("fixtures/gh-ghx-import-corpus/indexed-fan-in.ghx");
const UNKNOWN: &[u8] = include_bytes!("fixtures/gh-ghx-import-corpus/unknown-outputs.ghx");
const MISSING: &[u8] = include_bytes!("fixtures/gh-ghx-import-corpus/missing-fields.ghx");
const SETTINGS: &[u8] = include_bytes!("fixtures/gh-ghx-import-corpus/slider-settings.ghx");
const FOREIGN: &[u8] = include_bytes!("fixtures/gh-ghx-import-corpus/foreign-port-type.ghx");
const BINARY: &[u8] = include_bytes!("fixtures/gh-ghx-import-corpus/gripper_export.gh");
const SENTINEL: &[u8] = b"existing destination must not change";

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nodes-gh-corpus-{}-{stamp}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn guid(n: usize) -> String {
    format!("d8c00000-0000-4000-8000-{n:012}")
}

fn cli(command: &str, input: &Path, output: &Path, success: bool) -> Json {
    let result = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg(command)
        .arg(input)
        .arg(output)
        .output()
        .unwrap();
    let response: Json = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(
        result.status.code(),
        Some(if success { 0 } else { 1 }),
        "{command}: {response}; stderr={}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(response["ok"], success);
    if success {
        response["result"].clone()
    } else {
        response["error"].clone()
    }
}

#[test]
fn standard_guid_mapping_and_independent_scalar_chain_survive_cli_save() {
    let report = ghx::inspect(CHAIN).unwrap();
    assert_eq!(report.source_xml.as_bytes(), CHAIN);
    assert_eq!(report.summary.objects, 7);
    assert_eq!(report.summary.mapped_candidates, 7);
    assert_eq!(report.summary.resolved_connections, 9);
    assert_eq!(report.summary.unresolved_connections, 0);
    assert!(report.diagnostics.is_empty());
    let kinds = [
        NodeKind::Number,
        NodeKind::Number,
        NodeKind::Number,
        NodeKind::Add,
        NodeKind::Subtract,
        NodeKind::Multiply,
        NodeKind::Point,
    ];
    for (i, kind) in kinds.iter().enumerate() {
        assert_eq!(report.objects[i].candidate_node, Some(*kind));
        assert_eq!(report.objects[i].instance_guid, guid(i + 1));
    }
    let actual: Vec<_> = report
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
        actual,
        [
            (Some(0), None, 3, Some(0)),
            (Some(2), None, 3, Some(1)),
            (Some(3), Some(0), 4, Some(0)),
            (Some(1), None, 4, Some(1)),
            (Some(4), Some(0), 5, Some(0)),
            (Some(2), None, 5, Some(1)),
            (Some(3), Some(0), 6, Some(0)),
            (Some(4), Some(0), 6, Some(1)),
            (Some(5), Some(0), 6, Some(2)),
        ]
    );

    let scratch = Scratch::new();
    let input = scratch.path("chain.GHX");
    let json = scratch.path("report.json");
    let morph = scratch.path("chain.morph");
    fs::write(&input, CHAIN).unwrap();
    let inspected = cli("inspect-ghx", &input, &json, true);
    assert_eq!(inspected["evaluation_performed"], false);
    let from_disk: Json = serde_json::from_slice(&fs::read(json).unwrap()).unwrap();
    assert_eq!(from_disk["source_xml"], std::str::from_utf8(CHAIN).unwrap());
    cli("convert-ghx", &input, &morph, true);
    let project = persistence::load(&morph).unwrap();
    assert_eq!(project.graph.nodes.len(), kinds.len());
    let evaluation = Evaluator::default().evaluate(&project.graph, &|| false);
    let expected = [
        Value::Number(8.0),
        Value::Number(2.0),
        Value::Number(5.0),
        Value::Number(13.0),
        Value::Number(11.0),
        Value::Number(55.0),
        Value::Point([13.0, 11.0, 55.0]),
    ];
    for (i, (node, value)) in project.graph.nodes.iter().zip(&expected).enumerate() {
        assert_eq!(node.kind, kinds[i]);
        let tree = evaluation.outputs[&node.id].as_ref().unwrap();
        assert_eq!(tree.branches.len(), 1);
        assert_eq!(
            tree.branches.values().flatten().collect::<Vec<_>>(),
            [value]
        );
    }
    assert_eq!(fs::read(&input).unwrap(), CHAIN);
}

#[test]
fn source_indices_not_physical_xml_order_determine_fan_in() {
    let report = ghx::inspect(FANIN).unwrap();
    assert_eq!(report.summary.resolved_connections, 3);
    assert_eq!(report.objects[3].inputs[0].sources, [guid(2), guid(1)]);
    let order: Vec<_> = report
        .connections
        .iter()
        .map(|w| (w.source_object, w.target_port, w.source_order))
        .collect();
    assert_eq!(
        order,
        [
            (Some(1), Some(0), 0),
            (Some(0), Some(0), 1),
            (Some(2), Some(1), 0)
        ]
    );
    let project = ghx::convert(FANIN).unwrap();
    assert_eq!(project.graph.nodes.len(), 5);
    let helper = project
        .graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::MergeTree)
        .unwrap();
    assert_eq!(helper.inputs["a"], project.graph.nodes[1].id);
    assert_eq!(helper.inputs["b"], project.graph.nodes[0].id);
    let evaluation = Evaluator::default().evaluate(&project.graph, &|| false);
    let result = evaluation.outputs[&project.graph.nodes[3].id]
        .as_ref()
        .unwrap();
    assert_eq!(
        result
            .branches
            .values()
            .flatten()
            .cloned()
            .collect::<Vec<_>>(),
        [Value::Number(15.0), Value::Number(12.0)]
    );
}

#[test]
fn unknown_guid_multiple_outputs_and_unresolved_source_remain_inspectable() {
    let report = ghx::inspect(UNKNOWN).unwrap();
    assert_eq!(report.source_xml.as_bytes(), UNKNOWN);
    assert_eq!(report.summary.objects, 3);
    assert_eq!(report.summary.mapped_candidates, 2);
    assert_eq!(report.summary.unmapped_objects, 1);
    assert_eq!(report.summary.nonzero_library_ids, 1);
    assert_eq!(report.summary.connections, 4);
    assert_eq!(report.summary.resolved_connections, 3);
    assert_eq!(report.summary.unresolved_connections, 1);
    let unknown = &report.objects[1];
    assert_eq!(unknown.name, "Deconstruct Point");
    assert_eq!(unknown.component_guid, guid(901));
    assert_eq!(unknown.library_guid.as_deref(), Some(guid(902).as_str()));
    assert_eq!(unknown.candidate_node, None);
    let outputs: Vec<_> = unknown
        .outputs
        .iter()
        .map(|p| (p.index, p.instance_guid.as_str(), p.name.as_str()))
        .collect();
    let ids = [guid(302), guid(303), guid(304)];
    assert_eq!(
        outputs,
        [
            (Some(0), ids[0].as_str(), "X"),
            (Some(1), ids[1].as_str(), "Y"),
            (Some(2), ids[2].as_str(), "Z"),
        ]
    );
    let wires: Vec<_> = report
        .connections
        .iter()
        .map(|w| {
            (
                w.source_object,
                w.source_port,
                w.target_object,
                w.target_port,
                w.source_order,
            )
        })
        .collect();
    assert_eq!(
        wires,
        [
            (Some(0), None, 1, Some(0), 0),
            (Some(1), Some(1), 2, Some(0), 0),
            (Some(1), Some(0), 2, Some(0), 1),
            (None, None, 2, Some(1), 0),
        ]
    );
    assert_eq!(report.connections[3].source_guid, guid(999));
    assert!(
        report
            .diagnostics
            .iter()
            .any(|s| s.contains("unsupported object"))
    );
    assert!(
        report
            .diagnostics
            .iter()
            .any(|s| s.contains("unresolved source"))
    );
    let json = serde_json::to_string(&report).unwrap();
    assert!(json.contains("audit-only & 未知情報"));
    assert!(ghx::convert(UNKNOWN).is_err());
}

#[test]
fn missing_fields_are_not_invented_and_failed_import_is_atomic() {
    let report = ghx::inspect(MISSING).unwrap();
    assert_eq!(report.source_xml.as_bytes(), MISSING);
    assert_eq!(report.objects[0].position, None);
    assert!(report.objects[1].inputs[1].sources.is_empty());
    let scratch = Scratch::new();
    for (name, bytes) in [("missing.ghx", MISSING), ("unknown.ghx", UNKNOWN)] {
        let input = scratch.path(name);
        let output = scratch.path("existing.morph");
        let absent = scratch.path("absent.morph");
        fs::write(&input, bytes).unwrap();
        fs::write(&output, SENTINEL).unwrap();
        let (retained, converted) = ghx::prepare_import(&input).unwrap();
        assert_eq!(retained.source_xml.as_bytes(), bytes);
        assert!(converted.is_err());
        let error = cli("convert-ghx", &input, &output, false);
        assert_eq!(error["code"], "ghx_conversion_failed");
        assert_eq!(fs::read(output).unwrap(), SENTINEL);
        cli("convert-ghx", &input, &absent, false);
        assert!(!absent.exists());
        assert_eq!(fs::read(input).unwrap(), bytes);
    }
    // Fix only the pivot in memory: the independent missing default must still refuse.
    let repaired = std::str::from_utf8(MISSING).unwrap().replace(
        "<chunks count=\"1\"><chunk name=\"Slider\">",
        "<chunks count=\"2\"><chunk name=\"Attributes\"><items count=\"1\"><item name=\"Pivot\"><X>50</X><Y>50</Y></item></items></chunk><chunk name=\"Slider\">",
    );
    assert_ne!(repaired.as_bytes(), MISSING);
    assert_eq!(
        ghx::inspect(repaired.as_bytes()).unwrap().objects[0].position,
        Some([50.0, 50.0])
    );
    let Err(error) = ghx::convert(repaired.as_bytes()) else {
        panic!("missing default unexpectedly converted");
    };
    assert!(error.contains("missing explicit scalar default"), "{error}");
}

#[test]
fn licensed_binary_gh_is_explicitly_unsupported_without_writing() {
    assert_eq!(BINARY.len(), 157_922);
    let scratch = Scratch::new();
    for (name, binary_extension) in [("binary.gh", true), ("renamed.ghx", false)] {
        let input = scratch.path(name);
        let json = scratch.path("existing.json");
        let morph = scratch.path("existing.morph");
        fs::write(&input, BINARY).unwrap();
        fs::write(&json, SENTINEL).unwrap();
        fs::write(&morph, SENTINEL).unwrap();
        let inspection = cli("inspect-ghx", &input, &json, false);
        assert_eq!(inspection["code"], "ghx_inspection_failed");
        let conversion = cli("convert-ghx", &input, &morph, false);
        assert_eq!(conversion["code"], "ghx_conversion_failed");
        if binary_extension {
            assert!(
                inspection["message"]
                    .as_str()
                    .unwrap()
                    .contains("save .gh as GHX")
            );
            assert!(
                conversion["message"]
                    .as_str()
                    .unwrap()
                    .contains("save .gh as GHX")
            );
        }
        assert_eq!(fs::read(&json).unwrap(), SENTINEL);
        assert_eq!(fs::read(&morph).unwrap(), SENTINEL);
        assert_eq!(fs::read(&input).unwrap(), BINARY);
    }
}

// These are baseline reproductions, not compatibility successes. Run separately
// with --ignored --nocapture and revisit when the owning codec PR fixes the gap.
#[test]
#[ignore = "known codec gap: slider configuration accepted but not transferred"]
fn known_codec_gap_slider_settings_are_not_native_parameters() {
    let report = ghx::inspect(SETTINGS).unwrap();
    assert_eq!(report.source_xml.as_bytes(), SETTINGS);
    assert_eq!(report.objects[0].slider_value, Some(8.0));
    let project = ghx::convert(SETTINGS).unwrap();
    let node = &project.graph.nodes[0];
    assert_eq!(node.params["value"], 8.0);
    for key in ["min", "max", "digits", "interval", "snap_count"] {
        assert!(!node.params.contains_key(key), "unexpected preserved {key}");
    }
    eprintln!("KNOWN GAP: scalar value retained, authored slider configuration not represented");
}

#[test]
#[ignore = "known codec gap: scalar path checks port type count but not identity"]
fn known_codec_gap_foreign_input_type_is_accepted() {
    let report = ghx::inspect(FOREIGN).unwrap();
    assert_eq!(report.summary.mapped_candidates, 3);
    assert_eq!(report.source_xml.as_bytes(), FOREIGN);
    let project = ghx::convert(FOREIGN).unwrap();
    let evaluation = Evaluator::default().evaluate(&project.graph, &|| false);
    let result = evaluation.outputs[&project.graph.nodes[2].id]
        .as_ref()
        .unwrap();
    assert_eq!(
        result
            .branches
            .values()
            .flatten()
            .cloned()
            .collect::<Vec<_>>(),
        [Value::Number(10.0)]
    );
    eprintln!("KNOWN GAP: unknown parameter type was silently treated as scalar");
}
