use nodes::graph_api::capabilities::catalog;
use nodes::model::{DataType, Graph, NodeKind, Tree, Value};
use nodes::multi_port::{PortEvaluator, PortProject, PortRef};
use nodes::persistence::Project;
use serde_json::Value as Json;
use std::collections::BTreeMap;
use std::process::Command;

fn by_kind<'a>(catalog: &'a Json, kind: &str) -> &'a Json {
    catalog["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["kind"] == kind)
        .unwrap()
}

fn endpoint(node: u64, kind: &Json, index: usize) -> PortRef {
    PortRef {
        node,
        port: serde_json::from_value(kind["outputs"][index]["id"].clone()).unwrap(),
    }
}

fn numbers(values: &[f64]) -> Tree {
    Tree {
        branches: BTreeMap::from([(vec![0], values.iter().copied().map(Value::Number).collect())]),
    }
}

#[test]
fn cli_catalog_matches_library_and_published_signature_differences() {
    let response = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg("capabilities")
        .output()
        .unwrap();
    assert!(response.status.success());
    let envelope: Json = serde_json::from_slice(&response.stdout).unwrap();
    let actual = catalog();
    assert_eq!(envelope["result"]["catalog"], actual);
    let point = by_kind(&actual, "point");
    let vector = by_kind(&actual, "construct_vector");
    let dispatch = by_kind(&actual, "set_dispatch");
    assert_eq!(point["outputs"][1]["unit"], "mm");
    assert!(vector["outputs"][1]["unit"].is_null());
    assert_eq!(point["grasshopper_outputs"]["outputs"][0]["id"], "Pt");
    assert_eq!(vector["grasshopper_outputs"]["outputs"][1]["id"], "L");
    assert_eq!(dispatch["grasshopper_outputs"]["outputs"][0]["id"], "A");
    assert_eq!(dispatch["grasshopper_outputs"]["outputs"][1]["id"], "B");
    assert_eq!(
        dispatch["outputs"][1]["experimental_requires_unbaked_source"],
        true
    );
    assert_eq!(
        dispatch["outputs"][2]["experimental_requires_unbaked_source"],
        true
    );
}

#[test]
fn catalog_ids_select_actual_tuple_and_partition_values() {
    let actual = catalog();
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let vector = graph.add(NodeKind::ConstructVector, [0., 0.]).unwrap();
    let list = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let pattern = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let dispatch = graph.add(NodeKind::SetDispatch, [0., 0.]).unwrap();
    for (node, xyz) in [(point, [3., -5., 11.]), (vector, [7., 13., -17.])] {
        for (axis, value) in ["x", "y", "z"].into_iter().zip(xyz) {
            graph
                .node_mut(node)
                .unwrap()
                .params
                .insert(axis.into(), value);
        }
    }
    graph.bake_node(list, &numbers(&[10., 20., 30.])).unwrap();
    graph.bake_node(pattern, &numbers(&[1., 0.])).unwrap();
    let mut project = PortProject::from_legacy(Project::new("catalog", graph)).unwrap();
    for (source, input) in [(list, "list"), (pattern, "pattern")] {
        project
            .connect(PortRef::primary(source), dispatch, input)
            .unwrap();
    }
    let mut requests = Vec::new();
    let mut expected = Vec::new();
    for (node, kind, values) in [
        (point, "point", [3., -5., 11.]),
        (vector, "construct_vector", [7., 13., -17.]),
    ] {
        for (index, value) in values.into_iter().enumerate() {
            requests.push(endpoint(node, by_kind(&actual, kind), index + 1));
            expected.push(vec![value]);
        }
    }
    let kind = by_kind(&actual, "set_dispatch");
    requests.push(endpoint(dispatch, kind, 1));
    expected.push(vec![10., 30.]);
    requests.push(endpoint(dispatch, kind, 2));
    expected.push(vec![20.]);
    let mut evaluator = PortEvaluator::default();
    let result = evaluator.evaluate(&project, &requests, &|| false).unwrap();
    assert!(!result.cancelled);
    for (port, values) in requests.iter().zip(expected) {
        let tree = result.outputs[port].as_ref().unwrap();
        let got: Vec<_> = tree
            .branches
            .values()
            .flatten()
            .map(|value| value.number().unwrap())
            .collect();
        assert_eq!(got, values);
    }
    assert!(
        evaluator
            .evaluate(
                &project,
                &[PortRef {
                    node: dispatch,
                    port: 99,
                }],
                &|| false,
            )
            .is_err()
    );
}

#[test]
fn every_input_matches_registered_metadata() {
    let actual = catalog();
    let nodes = actual["nodes"].as_array().unwrap();
    assert_eq!(nodes.len(), NodeKind::all().len());
    for (node, kind) in nodes.iter().zip(NodeKind::all()) {
        let spec = kind.spec();
        assert_eq!(node["kind"], serde_json::json!(kind));
        assert_eq!(node["label"], spec.label);
        assert_eq!(node["category"], spec.category);
        assert_eq!(node["description"], spec.description);
        assert_eq!(node["keywords"], spec.keywords);
        assert_eq!(node["evaluation_guaranteed"], false);
        let inputs = node["inputs"].as_array().unwrap();
        assert_eq!(inputs.len(), spec.inputs.len());
        for (index, (port, input)) in inputs.iter().zip(spec.inputs).enumerate() {
            assert_eq!(port["id"], input.key);
            assert_eq!(port["label"], input.label);
            assert_eq!(port["type"], serde_json::json!(input.kind));
            assert_eq!(port["type_label_ja"], input.kind.label());
            let access = nodes::node_access::for_input(*kind, index).unwrap();
            assert_eq!(port["access"], access.label());
            assert_eq!(port["access_description"], access.description());
            assert_eq!(
                port["step"],
                serde_json::json!(input.default.map(|_| input.step))
            );
            if let Some(default) = input.default {
                let schema = &port["numeric_schema"];
                assert_eq!(schema["default"], default);
                assert_eq!(schema["minimum"], input.min);
                assert_eq!(schema["maximum"], input.max);
                assert_eq!(
                    schema["type"],
                    if input.integer { "integer" } else { "number" }
                );
            } else {
                assert!(port["numeric_schema"].is_null());
            }
            assert_eq!(port["unit_status"] == "reviewed", !port["unit"].is_null());
            if input.kind != DataType::Number {
                assert!(port["unit"].is_null());
            }
        }
    }
    // Cluster is created from a definition and is not listed in `NodeKind::all()`,
    // so every listed kind declares its inputs by node kind.
    for node in nodes {
        assert_ne!(node["kind"], "cluster");
        assert_eq!(node["input_declaration"], "fixed_by_node_kind");
    }
}

fn input<'a>(node: &'a Json, key: &str) -> &'a Json {
    node["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|port| port["id"] == key)
        .unwrap()
}

#[test]
fn reviewed_help_units_and_cad_availability_remain_distinct() {
    let actual = catalog();
    for (kind, key, unit) in [
        ("point", "x", "mm"),
        ("rotate", "angle", "deg"),
        ("sine", "phase", "deg"),
        ("degrees", "x", "rad"),
        ("radians", "x", "deg"),
        ("scale", "factor", "1"),
        ("rotate", "axis", "index"),
        ("circle", "segments", "count"),
    ] {
        assert_eq!(input(by_kind(&actual, kind), key)["unit"], unit);
    }
    assert_eq!(by_kind(&actual, "degrees")["outputs"][0]["unit"], "deg");
    assert_eq!(by_kind(&actual, "radians")["outputs"][0]["unit"], "rad");
    assert!(input(by_kind(&actual, "number"), "value")["unit"].is_null());
    assert!(input(by_kind(&actual, "move"), "geometry")["unit"].is_null());
    assert_eq!(actual["cad"]["direct_object_registry"]["available"], false);
    let commands = actual["cad"]["commands"].as_array().unwrap();
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0]["id"], "export_stl");
    assert_eq!(commands[0]["available"], true);
    assert_eq!(commands[0]["output"]["format"], "binary_stl");
    assert_eq!(commands[0]["output"]["unit"], "mm");
    assert_eq!(commands[0]["constraints"]["accepts_paths_in_json"], false);
    assert_eq!(commands[0]["constraints"]["printability_verified"], false);
}
