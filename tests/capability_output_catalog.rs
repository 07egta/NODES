use nodes::graph_api::capabilities::catalog;
use nodes::model::{Graph, NodeKind, Tree, Value};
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
    graph
        .bake_node(list, &numbers(&[10., 20., 30.]))
        .unwrap();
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
