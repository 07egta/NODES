//! Independent, synthetic GHX archive contracts. Not a Rhino certification.
use nodes::engine::Evaluator;
use nodes::ghx;
use nodes::model::{NodeKind, Value};
use std::path::Path;

const SCALAR: &[u8] = include_bytes!("fixtures/ghx-audit-dec08/scalar-chain.ghx");
const ORDER: &[u8] = include_bytes!("fixtures/ghx-audit-dec08/ordered-fan-in.ghx");
const OPAQUE: &[u8] = include_bytes!("fixtures/ghx-audit-dec08/opaque-multi-output.ghx");
const MISSING_SOURCE: &[u8] = include_bytes!("fixtures/ghx-audit-dec08/missing-source.ghx");
const MISSING_DEFAULT: &[u8] = include_bytes!("fixtures/ghx-audit-dec08/missing-default.ghx");
const EXTRA_OUTPUT: &[u8] = include_bytes!("fixtures/ghx-audit-dec08/mapped-extra-output.ghx");

fn guid(n: u32) -> String {
    format!("dec08000-2026-4a00-8000-{n:012}")
}

type Wire = (Option<usize>, Option<usize>, usize, Option<usize>, usize);

fn wire(w: &ghx::Connection) -> Wire {
    (
        w.source_object,
        w.source_port,
        w.target_object,
        w.target_port,
        w.source_order,
    )
}

#[test]
fn mixed_layout_scalar_chain_preserves_endpoint_identity_and_results() {
    let report = ghx::inspect(SCALAR).unwrap();
    assert_eq!(report.source_xml.as_bytes(), SCALAR);
    assert_eq!(report.summary.objects, 6);
    assert_eq!(report.summary.mapped_candidates, 6);
    assert_eq!(report.summary.resolved_connections, 8);
    assert!(report.diagnostics.is_empty());
    let kinds = [
        NodeKind::Point,
        NodeKind::Number,
        NodeKind::Subtract,
        NodeKind::Number,
        NodeKind::Add,
        NodeKind::Multiply,
    ];
    for (i, kind) in kinds.iter().enumerate() {
        assert_eq!(report.objects[i].index, i);
        assert_eq!(report.objects[i].candidate_node, Some(*kind));
    }
    assert_eq!(report.objects[1].slider_value, Some(2.0));
    assert_eq!(report.objects[3].slider_value, Some(7.0));
    assert_eq!(report.objects[0].inputs[2].name, "Z");
    assert_eq!(
        report.connections.iter().map(wire).collect::<Vec<_>>(),
        vec![
            (Some(5), Some(0), 0, Some(0), 0),
            (Some(3), None, 0, Some(1), 0),
            (Some(4), Some(0), 2, Some(0), 0),
            (Some(1), None, 2, Some(1), 0),
            (Some(1), None, 4, Some(0), 0),
            (Some(3), None, 4, Some(1), 0),
            (Some(2), Some(0), 5, Some(0), 0),
            (Some(1), None, 5, Some(1), 0),
        ]
    );
    let project = ghx::convert(SCALAR).unwrap();
    assert_eq!(project.graph.nodes.len(), 6);
    let expected = [
        Value::Point([14.0, 7.0, -3.0]),
        Value::Number(2.0),
        Value::Number(7.0),
        Value::Number(7.0),
        Value::Number(9.0),
        Value::Number(14.0),
    ];
    let evaluation = Evaluator::default().evaluate(&project.graph, &|| false);
    for (i, value) in expected.iter().enumerate() {
        let node = &project.graph.nodes[i];
        assert_eq!(node.kind, kinds[i]);
        let tree = evaluation.outputs[&node.id].as_ref().unwrap();
        assert_eq!(tree.branches.len(), 1);
        assert_eq!(
            tree.branches.values().flatten().collect::<Vec<_>>(),
            vec![value]
        );
    }
}

#[test]
fn source_index_not_xml_order_controls_fan_in() {
    let report = ghx::inspect(ORDER).unwrap();
    assert_eq!(report.source_xml.as_bytes(), ORDER);
    assert!(report.diagnostics.is_empty());
    assert_eq!(
        report.objects[0].inputs[0].sources,
        vec![guid(220), guid(210)]
    );
    assert_eq!(
        report.connections.iter().map(wire).collect::<Vec<_>>(),
        vec![
            (Some(2), None, 0, Some(0), 0),
            (Some(1), None, 0, Some(0), 1),
            (Some(1), None, 0, Some(1), 0),
        ]
    );
    let project = ghx::convert(ORDER).unwrap();
    let evaluation = Evaluator::default().evaluate(&project.graph, &|| false);
    let result = evaluation.outputs[&project.graph.nodes[0].id]
        .as_ref()
        .unwrap();
    assert_eq!(result.branches.len(), 1);
    assert_eq!(
        result
            .branches
            .values()
            .flatten()
            .cloned()
            .collect::<Vec<_>>(),
        vec![Value::Number(9.0), Value::Number(4.0)]
    );
}

#[test]
fn opaque_component_retains_both_outputs_and_payload_but_never_converts() {
    let report = ghx::inspect(OPAQUE).unwrap();
    assert_eq!(report.source_xml.as_bytes(), OPAQUE);
    assert_eq!(report.summary.unmapped_objects, 1);
    assert_eq!(report.summary.nonzero_library_ids, 1);
    assert_eq!(report.summary.resolved_connections, 4);
    assert_eq!(report.objects[0].candidate_node, None);
    assert_eq!(
        report.objects[0].library_guid.as_deref(),
        Some(guid(901).as_str())
    );
    assert_eq!(report.objects[0].outputs[0].instance_guid, guid(112));
    assert_eq!(report.objects[0].outputs[1].instance_guid, guid(113));
    assert_eq!(
        report.connections.iter().map(wire).collect::<Vec<_>>(),
        vec![
            (Some(2), None, 0, Some(0), 0),
            (Some(0), Some(1), 1, Some(0), 0),
            (Some(0), Some(0), 1, Some(0), 1),
            (Some(2), None, 1, Some(1), 0),
        ]
    );
    let object = serde_json::to_string(&report.objects[0]).unwrap();
    assert!(object.contains("OpaqueMetadata"));
    assert!(object.contains("fixture-only opaque payload & 日本語"));
    let error = ghx::convert(OPAQUE).unwrap_err();
    assert!(error.contains("unsupported object"), "{error}");
}

#[test]
fn dangling_source_and_missing_default_are_distinct_failures() {
    let report = ghx::inspect(MISSING_SOURCE).unwrap();
    assert_eq!(report.source_xml.as_bytes(), MISSING_SOURCE);
    assert_eq!(report.summary.unresolved_connections, 1);
    assert_eq!(report.connections[0].source_guid, guid(999));
    assert_eq!(wire(&report.connections[0]), (None, None, 0, Some(0), 0));
    let error = ghx::convert(MISSING_SOURCE).unwrap_err();
    assert!(error.contains("unresolved source"), "{error}");

    let report = ghx::inspect(MISSING_DEFAULT).unwrap();
    assert_eq!(report.source_xml.as_bytes(), MISSING_DEFAULT);
    assert!(report.diagnostics.is_empty());
    assert_eq!(report.summary.mapped_candidates, 6);
    let error = ghx::convert(MISSING_DEFAULT).unwrap_err();
    assert!(error.contains("missing explicit scalar default"), "{error}");
}

#[test]
fn mapped_guid_is_not_a_multi_output_conversion_certificate() {
    let report = ghx::inspect(EXTRA_OUTPUT).unwrap();
    assert_eq!(report.source_xml.as_bytes(), EXTRA_OUTPUT);
    assert_eq!(report.summary.mapped_candidates, 6);
    assert!(report.diagnostics.is_empty());
    assert_eq!(report.objects[4].outputs[1].instance_guid, guid(54));
    assert_eq!(
        wire(&report.connections[2]),
        (Some(4), Some(1), 2, Some(0), 0)
    );
    let error = ghx::convert(EXTRA_OUTPUT).unwrap_err();
    assert!(
        error.contains("unexpected scalar component port structure"),
        "{error}"
    );
}

#[test]
fn binary_extension_is_rejected_not_mislabeled_as_compatible() {
    // This is an extension-only negative control, deliberately NOT a GH binary.
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ghx-audit-dec08/extension-only.gh");
    let error = ghx::prepare_import(&path).unwrap_err();
    assert!(error.contains("only .ghx is supported"), "{error}");
}

#[test]
fn slider_metadata_gap_is_observable_without_modifying_codec() {
    // This is a known limitation probe, not a full slider parity assertion.
    let report = ghx::inspect(SCALAR).unwrap();
    let raw = serde_json::to_value(&report.objects[1]).unwrap();
    // Prefer direct semantic evidence: source is byte-exact, scalar value is imported.
    assert_eq!(report.source_xml.as_bytes(), SCALAR);
    assert_eq!(report.objects[1].slider_value, Some(2.0));
    let serialized = serde_json::to_string(&raw).unwrap();
    assert!(serialized.contains("Min") && serialized.contains("-2.5"));
    assert!(serialized.contains("Max") && serialized.contains("12.5"));
    assert!(serialized.contains("Digits"));
    let p = ghx::convert(SCALAR).unwrap();
    let node = &p.graph.nodes[1];
    assert_eq!(node.params.get("value"), Some(&2.0));
    let spec = &node.kind.spec().inputs[0];
    eprintln!(
        "GH slider source range [-2.5, 12.5], native Number range [{}, {}]",
        spec.min, spec.max
    );
    assert_ne!(
        (spec.min, spec.max),
        (-2.5, 12.5),
        "gap resolved; update audit"
    );
}
