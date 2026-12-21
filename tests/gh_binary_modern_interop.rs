//! Independent modern GHX and actual GH binary import boundary contracts.
use nodes::engine::Evaluator;
use nodes::ghx;
use nodes::model::{NodeKind, Value};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const SCALAR: &[u8] = include_bytes!("fixtures/gh-binary-modern-interop/modern-scalar.ghx");
const FAN: &[u8] = include_bytes!("fixtures/gh-binary-modern-interop/modern-b-fanin.ghx");
const OPAQUE: &[u8] = include_bytes!("fixtures/gh-binary-modern-interop/modern-opaque.ghx");
const MISSING: &[u8] = include_bytes!("fixtures/gh-binary-modern-interop/missing-output-type.ghx");
const BINARY: &[u8] = include_bytes!("fixtures/gh-binary-modern-interop/upstream/simple_def.gh");

fn guid(n: u32) -> String {
    format!("d08b0000-0000-4000-8000-{n:012x}")
}

#[test]
fn modern_scalar_uses_parameter_indices_not_chunk_order() {
    let report = ghx::inspect(SCALAR).unwrap();
    assert_eq!(report.source_xml.as_bytes(), SCALAR);
    assert_eq!(report.summary.objects, 3);
    assert_eq!(report.summary.mapped_candidates, 3);
    assert_eq!(report.summary.resolved_connections, 2);
    assert!(report.diagnostics.is_empty());
    assert_eq!(report.objects[0].slider_value, Some(8.0));
    assert_eq!(report.objects[1].slider_value, Some(3.5));
    assert_eq!(report.objects[2].candidate_node, Some(NodeKind::Add));
    assert_eq!(report.objects[2].outputs[0].instance_guid, guid(32));
    for (i, wire) in report.connections.iter().enumerate() {
        assert_eq!(wire.source_object, Some(i));
        assert_eq!(wire.source_port, None);
        assert_eq!(wire.target_object, 2);
        assert_eq!(wire.target_port, Some(i));
        assert_eq!(wire.source_order, 0);
    }
    let project = ghx::convert(SCALAR).unwrap();
    let nodes = &project.graph.nodes;
    assert_eq!(nodes.len(), 3);
    assert_eq!(nodes[2].inputs["a"], nodes[0].id);
    assert_eq!(nodes[2].inputs["b"], nodes[1].id);
    let result = Evaluator::default().evaluate(&project.graph, &|| false);
    let output = result.outputs[&nodes[2].id].as_ref().unwrap();
    assert_eq!(
        output.branches.values().flatten().collect::<Vec<_>>(),
        vec![&Value::Number(11.5)]
    );
}

#[test]
fn modern_fan_in_on_second_input_preserves_explicit_source_order() {
    let report = ghx::inspect(FAN).unwrap();
    assert_eq!(report.source_xml.as_bytes(), FAN);
    assert_eq!(report.summary.objects, 4);
    assert_eq!(report.summary.resolved_connections, 3);
    assert!(report.diagnostics.is_empty());
    let actual: Vec<_> = report
        .connections
        .iter()
        .map(|w| (w.source_object, w.target_port, w.source_order))
        .collect();
    assert_eq!(
        actual,
        vec![
            (Some(2), Some(0), 0),
            (Some(1), Some(1), 0),
            (Some(0), Some(1), 1),
        ]
    );

    let project = ghx::convert(FAN).unwrap();
    let nodes = &project.graph.nodes;
    assert_eq!(nodes.len(), 5);
    assert_eq!(nodes[3].kind, NodeKind::Add);
    assert_eq!(nodes[4].kind, NodeKind::MergeTree);
    assert_eq!(nodes[3].inputs["a"], nodes[2].id);
    assert_eq!(nodes[3].inputs["b"], nodes[4].id);
    assert_eq!(nodes[4].inputs["a"], nodes[1].id);
    assert_eq!(nodes[4].inputs["b"], nodes[0].id);
    let result = Evaluator::default().evaluate(&project.graph, &|| false);
    let output = result.outputs[&nodes[3].id].as_ref().unwrap();
    assert_eq!(
        output.branches.values().flatten().collect::<Vec<_>>(),
        vec![&Value::Number(9.5), &Value::Number(1.5)]
    );
}

#[test]
fn opaque_modern_output_indices_are_not_parameter_type_ids() {
    let report = ghx::inspect(OPAQUE).unwrap();
    assert_eq!(report.source_xml.as_bytes(), OPAQUE);
    assert_eq!(report.summary.objects, 3);
    assert_eq!(report.summary.mapped_candidates, 2);
    assert_eq!(report.summary.unmapped_objects, 1);
    assert_eq!(report.summary.nonzero_library_ids, 1);
    assert_eq!(report.summary.resolved_connections, 3);
    assert_eq!(report.summary.unresolved_connections, 0);
    let opaque = &report.objects[1];
    assert_eq!(opaque.candidate_node, None);
    assert_eq!(opaque.library_guid.as_deref(), Some(guid(901).as_str()));
    assert_eq!(opaque.outputs.len(), 3);
    for (i, id) in [62, 63, 64].into_iter().enumerate() {
        assert_eq!(opaque.outputs[i].index, Some(i));
        assert_eq!(opaque.outputs[i].instance_guid, guid(id));
    }
    let expected = [
        (Some(0), None, 1, Some(0), 0),
        (Some(1), Some(1), 2, Some(0), 0),
        (Some(1), Some(0), 2, Some(1), 0),
    ];
    let actual: Vec<_> = report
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
    assert_eq!(actual, expected);
    assert_eq!(report.connections[1].source_guid, guid(63));
    assert_eq!(report.connections[2].source_guid, guid(62));
    assert!(
        report
            .diagnostics
            .iter()
            .any(|s| s.contains("unsupported object"))
    );
    assert!(ghx::convert(OPAQUE).is_err());
}

#[test]
fn missing_parameter_type_does_not_become_a_successful_conversion() {
    let report = ghx::inspect(MISSING).unwrap();
    assert_eq!(report.source_xml.as_bytes(), MISSING);
    assert_eq!(report.summary.mapped_candidates, 3);
    assert_eq!(report.summary.resolved_connections, 2);
    assert!(report.diagnostics.is_empty());
    assert!(matches!(
        ghx::convert(MISSING),
        Err(message) if message.contains("inconsistent OutputCount")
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
            "nodes-gh-binary-modern-{}-{stamp}-{sequence}",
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
fn genuine_gh_binary_is_refused_without_replacing_outputs() {
    assert_eq!(BINARY.len(), 2817);
    let temp = TempDir::new();
    let input = temp.0.join("simple_def.gh");
    let renamed = temp.0.join("simple_def.ghx");
    let report_path = temp.0.join("report.json");
    let output = temp.0.join("destination.morph");
    fs::write(&input, BINARY).unwrap();
    fs::write(&renamed, BINARY).unwrap();
    fs::write(&report_path, b"existing report").unwrap();
    fs::write(&output, b"existing project").unwrap();

    assert!(matches!(
        ghx::prepare_import(&input),
        Err(message) if message.contains("only .ghx is supported")
    ));
    assert!(matches!(
        ghx::convert_path(&input),
        Err(message) if message.contains("only .ghx is supported")
    ));
    // A suffix change is not a conversion. No binary decoder is exercised.
    assert!(ghx::inspect(BINARY).is_err());
    for path in [&input, &renamed] {
        assert!(ghx::inspect_file(path, &report_path).is_err());
        assert!(ghx::convert_file(path, &output).is_err());
        assert_eq!(fs::read(path).unwrap(), BINARY);
        assert_eq!(fs::read(&report_path).unwrap(), b"existing report");
        assert_eq!(fs::read(&output).unwrap(), b"existing project");
    }
}
