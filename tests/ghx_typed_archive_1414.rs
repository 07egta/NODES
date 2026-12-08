//! GHX-only typed scalar and opaque migration regressions.
use nodes::{
    engine::Evaluator,
    ghx,
    model::Value,
    persistence::{self, Project},
};

const SCALAR: &str = include_str!("../examples/interop/scalar-point.ghx");
const OPAQUE: &str = include_str!("fixtures/ghx/typed-cluster-opaque-1414.ghx");

fn with_default(attributes: &str, value: &str) -> String {
    let needle = "<item name=\"number\">2</item>";
    assert_eq!(SCALAR.matches(needle).count(), 1);
    SCALAR.replace(
        needle,
        &format!("<item name=\"number\"{attributes}>{value}</item>"),
    )
}

fn point_value(project: &Project) -> Value {
    let result = Evaluator::default().evaluate(&project.graph, &|| false);
    result.outputs[&project.graph.nodes[1].id]
        .as_ref()
        .unwrap()
        .branches
        .values()
        .flatten()
        .next()
        .unwrap()
        .clone()
}

#[test]
fn typed_defaults_and_native_save_reopen_keep_numeric_values() {
    let cases = [
        ("", "2", 2.0),
        (" type_name=\"gh_double\" type_code=\"6\"", "-2.5", -2.5),
        (" type_name=\"gh_int32\" type_code=\"3\"", "-12", -12.0),
        (" type_code=\"4\"", "12", 12.0),
        (
            " type_name=\"gh_single\" type_code=\"5\"",
            "0.1",
            f64::from(0.1_f32),
        ),
        (" type_name=\"gh_double\"", "0.1", 0.1),
    ];
    for (attributes, value, expected) in cases {
        let xml = with_default(attributes, value);
        let project = ghx::convert(xml.as_bytes()).unwrap();
        let oracle = Value::Point([7.0, expected, 3.0]);
        assert_eq!(point_value(&project), oracle);
        let bytes = persistence::encode_normal_copy(&project).unwrap();
        let reopened = persistence::decode_project(&bytes).unwrap();
        assert_eq!(point_value(&reopened), oracle);
        assert_eq!(ghx::inspect(xml.as_bytes()).unwrap().source_xml, xml);
    }
}

#[test]
fn malformed_or_unrepresentable_types_are_refused_not_coerced() {
    let cases = [
        (" type_name=\"gh_int32\"", "2.5", "int32"),
        (" type_code=\"3\"", "2147483648", "int32"),
        (" type_name=\"gh_int64\"", "2e0", "int64"),
        (" type_code=\"4\"", "9223372036854775808", "int64"),
        (" type_code=\"4\"", "9007199254740993", "exactly"),
        (" type_code=\"4\"", "9223372036854775807", "exactly"),
        (" type_code=\"5\"", "1e100", "single"),
        (" type_code=\"5\"", "NaN", "single"),
        (" type_code=\"7\"", "0.1", "decimal"),
        (" type_code=\"1\"", "1", "type_code"),
        (" type_name=\"gh_string\"", "2", "numeric scalar"),
        (
            " type_name=\"gh_double\" type_code=\"3\"",
            "2",
            "conflicting",
        ),
    ];
    for (attributes, value, expected) in cases {
        let xml = with_default(attributes, value);
        let report = ghx::inspect(xml.as_bytes()).unwrap();
        assert_eq!(report.source_xml, xml);
        let error = ghx::convert(xml.as_bytes()).err().expect("must refuse");
        assert!(error.contains(expected), "{attributes}: {error}");
    }
}

#[test]
fn opaque_cluster_archive_roundtrip_preserves_wires_types_and_unknowns() {
    let report = ghx::inspect(OPAQUE.as_bytes()).unwrap();
    assert_eq!(report.summary.objects, 3);
    assert_eq!(report.summary.unmapped_objects, 3);
    assert_eq!(report.summary.resolved_connections, 4);
    assert_eq!(report.summary.unresolved_connections, 1);
    assert_eq!(report.objects[0].outputs.len(), 3);
    assert_eq!(report.objects[1].inputs.len(), 2);
    assert_eq!(report.objects[1].outputs.len(), 2);

    let route = report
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
        .collect::<Vec<_>>();
    assert_eq!(
        route,
        vec![
            (Some(0), Some(1), 1, Some(0), 0),
            (Some(0), Some(0), 1, Some(0), 1),
            (None, None, 1, Some(1), 0),
            (Some(1), Some(1), 2, Some(0), 0),
            (Some(1), Some(0), 2, Some(0), 1),
        ]
    );
    assert_eq!(
        report.connections[2].source_guid,
        "000003e7-0000-4000-8000-000000000001"
    );
    let port = serde_json::to_value(&report.objects[1].inputs[1]).unwrap();
    let details = port["details"].to_string();
    for token in [
        "gh_bool",
        "gh_int64",
        "9007199254740993",
        "{0;3}",
        "{4;9}",
        "{10}",
        "gh_string",
        "未知 <データ>",
    ] {
        assert!(details.contains(token), "missing {token}");
    }
    let cluster = serde_json::to_value(&report.objects[1]).unwrap();
    let cluster_details = cluster["details"].to_string();
    assert!(cluster_details.contains("SyntheticClusterPayload"));
    assert!(cluster_details.contains("AAEC/w=="));
    assert!(cluster_details.contains("keep & preserve"));
    assert!(report.diagnostics.iter().any(|d| d.contains("Cluster")));
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.contains("unresolved source"))
    );
    assert!(ghx::convert(OPAQUE.as_bytes()).is_err());

    // JSON is the existing inert archive, not a native GHX writer.
    let json = serde_json::to_vec(&report).unwrap();
    let restored: serde_json::Value = serde_json::from_slice(&json).unwrap();
    let original = restored["source_xml"].as_str().unwrap();
    assert_eq!(original.as_bytes(), OPAQUE.as_bytes());
    let inspected_again = ghx::inspect(original.as_bytes()).unwrap();
    assert_eq!(serde_json::to_value(inspected_again).unwrap(), restored);
}
