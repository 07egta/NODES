//! Graph API v1 parameter boundary: only JSON numbers are native editable values.
//! String/boolean JSON tokens are deliberately rejected, not silently coerced.
//! ParamToggle and ParamBoolean have numeric (0/1) outputs, not a distinct type.
use nodes::graph_api::{self, Edit, Request};
use nodes::model::{Graph, NodeId, NodeKind, Value};
use serde_json::{Value as Json, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn request(edits: Json) -> Request {
    graph_api::parse_request(
        &serde_json::to_vec(&json!({"api_version": 1, "edits": edits})).unwrap(),
    )
    .unwrap()
}

fn set(id: NodeId, input: &str, value: f64) -> Json {
    json!({"op": "set", "node": id.to_string(), "input": input, "value": value})
}

fn scalar(graph: &Graph, id: NodeId, expected: f64) {
    let evaluation = graph_api::evaluate(graph, &|| false).unwrap();
    assert!(!evaluation.cancelled);
    let tree = evaluation.outputs[&id].as_ref().unwrap();
    let items: Vec<_> = tree.branches.values().flatten().collect();
    assert_eq!(items, vec![&Value::Number(expected)]);
}

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    assert!(graph_api::permitted(kind));
    graph.add(kind, [0.0, 0.0]).unwrap()
}

#[test]
fn stored_fallback_and_evaluated_value_are_distinct_until_disconnect() {
    let mut graph = Graph::default();
    let source = add(&mut graph, NodeKind::Number);
    let sum = add(&mut graph, NodeKind::Add);
    let other = add(&mut graph, NodeKind::Number);
    graph.connect(source, sum, "a").unwrap();

    graph_api::apply(
        &mut graph,
        &request(json!([
            set(source, "value", -2.5),
            set(sum, "a", 6.25),
            set(sum, "b", 0.5)
        ])),
    )
    .unwrap();
    assert_eq!(graph.node(sum).unwrap().params["a"], 6.25);
    assert_eq!(graph.node(sum).unwrap().inputs["a"], source);
    scalar(&graph, source, -2.5);
    scalar(&graph, sum, -2.0);
    scalar(&graph, other, 1.0);

    graph_api::apply(
        &mut graph,
        &request(json!([{"op": "disconnect", "to": sum.to_string(), "input": "a"}])),
    )
    .unwrap();
    assert!(!graph.node(sum).unwrap().inputs.contains_key("a"));
    scalar(&graph, sum, 6.75);

    graph_api::apply(
        &mut graph,
        &request(json!([{"op": "reset", "node": sum.to_string(), "input": "b"}])),
    )
    .unwrap();
    assert_eq!(graph.node(sum).unwrap().params["b"], 10.0);
    scalar(&graph, sum, 16.25);
    scalar(&graph, other, 1.0);
}

#[test]
fn integer_toggle_and_boolean_conversion_keep_numeric_contract() {
    let mut graph = Graph::default();
    let integer = add(&mut graph, NodeKind::ParamInteger);
    let toggle = add(&mut graph, NodeKind::ParamToggle);
    let boolean = add(&mut graph, NodeKind::ParamBoolean);
    let product = add(&mut graph, NodeKind::Multiply);
    graph.connect(integer, product, "a").unwrap();
    graph.connect(toggle, product, "b").unwrap();

    for (number, flag, input, converted, result) in [
        (-3.0, 1.0, -2.0, 1.0, -3.0),
        (7.0, 0.0, 0.0, 0.0, 0.0),
        (7.0, 1.0, 0.25, 1.0, 7.0),
    ] {
        graph_api::apply(
            &mut graph,
            &request(json!([
                set(integer, "value", number),
                set(toggle, "on", flag),
                set(boolean, "value", input)
            ])),
        )
        .unwrap();
        assert_eq!(graph.node(integer).unwrap().params["value"], number);
        assert_eq!(graph.node(toggle).unwrap().params["on"], flag);
        assert_eq!(graph.node(boolean).unwrap().params["value"], input);
        scalar(&graph, integer, number);
        scalar(&graph, toggle, flag);
        scalar(&graph, boolean, converted);
        scalar(&graph, product, result);
    }
}

#[test]
fn json_wrong_types_fail_before_any_parameter_write() {
    let mut graph = Graph::default();
    let id = add(&mut graph, NodeKind::ParamToggle);
    let original = graph.clone();
    for invalid in [
        json!(true),
        json!(false),
        json!("1"),
        json!("日本語"),
        Json::Null,
        json!([1]),
        json!({"value": 1}),
    ] {
        let raw = json!({"api_version": 1, "edits": [
            set(id, "on", 1.0),
            {"op": "set", "node": id.to_string(), "input": "on", "value": invalid}
        ]});
        assert!(
            graph_api::parse_request(&serde_json::to_vec(&raw).unwrap()).is_err(),
            "{raw}"
        );
        assert_eq!(graph, original);
    }
    assert!(
        graph_api::parse_request(
            br#"{"api_version":1,"edits":[{"op":"set","node":"0","input":"on","value":1e400}]}"#
        )
        .is_err()
    );
    graph_api::apply(&mut graph, &request(json!([set(id, "on", 1.0)]))).unwrap();
    scalar(&graph, id, 1.0);
}

#[test]
fn inclusive_bounds_and_invalid_numeric_batch_preserve_original() {
    let mut graph = Graph::default();
    let number = add(&mut graph, NodeKind::Number);
    let integer = add(&mut graph, NodeKind::ParamInteger);
    let toggle = add(&mut graph, NodeKind::ParamToggle);
    for (n, i, flag) in [
        (-1e6, f64::from(i32::MIN), 0.0),
        (1e6, f64::from(i32::MAX), 1.0),
    ] {
        graph_api::apply(
            &mut graph,
            &request(json!([
                set(number, "value", n),
                set(integer, "value", i),
                set(toggle, "on", flag)
            ])),
        )
        .unwrap();
        scalar(&graph, number, n);
        scalar(&graph, integer, i);
        scalar(&graph, toggle, flag);
    }
    let original = graph.clone();
    for (id, key, invalid) in [
        (number, "value", -1_000_001.0),
        (number, "value", 1_000_001.0),
        (integer, "value", 1.5),
        (integer, "value", f64::from(i32::MAX) + 1.0),
        (toggle, "on", -1.0),
        (toggle, "on", 0.5),
        (toggle, "on", 2.0),
        (number, "value", f64::NAN),
        (number, "value", f64::INFINITY),
        (number, "value", f64::NEG_INFINITY),
        (number, "missing", 0.0),
    ] {
        // Programmatic API can receive nonfinite f64s even though JSON cannot.
        let edit = Request {
            api_version: graph_api::API_VERSION,
            edits: vec![
                Edit::Set {
                    node: number.to_string(),
                    input: "value".into(),
                    value: 42.0,
                },
                Edit::Set {
                    node: id.to_string(),
                    input: key.into(),
                    value: invalid,
                },
            ],
        };
        assert!(graph_api::apply(&mut graph, &edit).is_err(), "{edit:?}");
        assert_eq!(graph, original);
        scalar(&graph, number, 1e6);
    }
}

struct TempDirectory(PathBuf);

impl TempDirectory {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = format!(
            "{stamp}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(format!(
            "nodes-parameter-api-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cli(command: &str, paths: &[&Path], code: i32) -> Json {
    let output = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg(command)
        .args(paths)
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(code), "{report}");
    assert_eq!(report["ok"], code == 0);
    assert_eq!(report["api_version"], 1);
    report
}

fn preview(report: &Json, id: NodeId, expected: f64) {
    let node = report["result"]["evaluation"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["node_id"] == id)
        .unwrap();
    assert_eq!(node["data"]["item_count"], 1);
    assert_eq!(node["data"]["preview"][0]["value"], expected);
}

#[test]
fn real_cli_toggle_roundtrip_and_invalid_inputs_preserve_destination() {
    let directory = TempDirectory::new();
    let source = directory.0.join("source.morph");
    let destination = directory.0.join("edited.morph");
    let edit = directory.0.join("edit.json");
    let mut graph = Graph::default();
    let toggle = add(&mut graph, NodeKind::ParamToggle);
    let product = add(&mut graph, NodeKind::Multiply);
    graph.connect(toggle, product, "a").unwrap();
    graph_api::save(&graph, &source).unwrap();
    let source_bytes = fs::read(&source).unwrap();

    let valid = json!({"api_version": 1, "edits": [
        set(toggle, "on", 1.0), set(product, "b", -4.25)
    ]});
    fs::write(&edit, serde_json::to_vec(&valid).unwrap()).unwrap();
    let applied = cli("apply", &[&source, &edit, &destination], 0);
    preview(&applied, toggle, 1.0);
    preview(&applied, product, -4.25);
    let loaded = graph_api::load_safe(&destination).unwrap();
    assert_eq!(loaded.graph.node(toggle).unwrap().params["on"], 1.0);
    assert_eq!(loaded.graph.node(product).unwrap().params["b"], -4.25);
    assert_eq!(loaded.graph.node(product).unwrap().inputs["a"], toggle);
    preview(&cli("evaluate", &[&destination], 0), product, -4.25);
    let destination_bytes = fs::read(&destination).unwrap();

    for (invalid, code) in [
        (json!(true), "invalid_request"),
        (json!("日本語"), "invalid_request"),
        (json!(0.5), "apply_failed"),
        (json!(2), "apply_failed"),
    ] {
        let raw = json!({"api_version": 1, "edits": [
            set(product, "b", 12.0),
            {"op": "set", "node": toggle.to_string(), "input": "on", "value": invalid}
        ]});
        fs::write(&edit, serde_json::to_vec(&raw).unwrap()).unwrap();
        let failed = cli("apply", &[&source, &edit, &destination], 1);
        assert_eq!(failed["error"]["code"], code);
        assert!(failed["error"]["message"].is_string());
        assert_eq!(fs::read(&source).unwrap(), source_bytes);
        assert_eq!(fs::read(&destination).unwrap(), destination_bytes);
    }
    preview(&cli("evaluate", &[&destination], 0), product, -4.25);
}
