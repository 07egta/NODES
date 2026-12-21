//! Graph API v1: reserved numeric settings are editable through the existing Set op.
//! Ordinary scalar/boolean boundaries belong to external_parameter_contract_v1 (#1733).
use nodes::graph_api;
use nodes::model::{Graph, NodeId, NodeKind, Value};
use serde_json::{Value as Json, json};

const MATCH: &str = "__data_matching";
const TRANSFORM: &str = "__tree_port:a";
const WIRE: &str = "__wire:a";

fn set(node: NodeId, input: &str, value: Json) -> Json {
    json!({"op": "set", "node": node.to_string(), "input": input, "value": value})
}

fn apply(graph: &mut Graph, edits: Vec<Json>) -> Result<(), String> {
    let bytes = serde_json::to_vec(&json!({"api_version": 1, "edits": edits})).unwrap();
    let request = graph_api::parse_request(&bytes)?;
    graph_api::apply(graph, &request)?;
    Ok(())
}

fn fixture() -> (Graph, NodeId, NodeId, NodeId) {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Series, [0., 0.]).unwrap();
    let b = graph.add(NodeKind::Series, [0., 100.]).unwrap();
    let sum = graph.add(NodeKind::Add, [200., 0.]).unwrap();
    graph.connect(a, sum, "a").unwrap();
    graph.connect(b, sum, "b").unwrap();
    apply(
        &mut graph,
        vec![
            set(a, "start", json!(1)),
            set(a, "step", json!(2)),
            set(a, "count", json!(3)),
            set(b, "start", json!(10)),
            set(b, "step", json!(10)),
            set(b, "count", json!(2)),
        ],
    )
    .unwrap();
    (graph, a, b, sum)
}

fn numbers(graph: &Graph, id: NodeId) -> Vec<f64> {
    let evaluation = graph_api::evaluate(graph, &|| false).unwrap();
    assert!(!evaluation.cancelled);
    let tree = evaluation.outputs[&id].as_ref().unwrap();
    tree.branches
        .values()
        .flatten()
        .map(|item| match item {
            Value::Number(n) => *n,
            other => panic!("expected number, got {other:?}"),
        })
        .collect()
}

#[test]
fn numeric_matching_transform_and_wire_settings_edit_real_graph() {
    let (mut graph, a, b, sum) = fixture();
    let original_a = graph.node(a).unwrap().clone();
    let original_b = graph.node(b).unwrap().clone();

    // Unequal lengths distinguish longest, shortest and cross matching.
    for (mode, expected) in [
        (0, vec![11., 23., 25.]),
        (1, vec![11., 23.]),
        (2, vec![11., 13., 15., 21., 23., 25.]),
    ] {
        apply(&mut graph, vec![set(sum, MATCH, json!(mode))]).unwrap();
        assert_eq!(graph.node(sum).unwrap().params[MATCH], f64::from(mode));
        let mut actual = numbers(&graph, sum);
        if mode == 2 {
            // The cross-product membership matters here, not its traversal order.
            actual.sort_by(f64::total_cmp);
        }
        assert_eq!(actual, expected);
    }

    // Reverse the incoming values, then verify the wire display option is inert.
    apply(
        &mut graph,
        vec![set(sum, MATCH, json!(0)), set(sum, TRANSFORM, json!(4))],
    )
    .unwrap();
    assert_eq!(graph.node(sum).unwrap().params[TRANSFORM], 4.);
    for mode in 0..=2 {
        apply(&mut graph, vec![set(sum, WIRE, json!(mode))]).unwrap();
        assert_eq!(graph.node(sum).unwrap().params[WIRE], f64::from(mode));
        assert_eq!(numbers(&graph, sum), vec![15., 23., 21.]);
    }
    apply(&mut graph, vec![set(sum, TRANSFORM, json!(0))]).unwrap();
    assert_eq!(numbers(&graph, sum), vec![11., 23., 25.]);
    assert_eq!(graph.node(sum).unwrap().inputs["a"], a);
    assert_eq!(graph.node(sum).unwrap().inputs["b"], b);
    assert_eq!(graph.node(a).unwrap(), &original_a);
    assert_eq!(graph.node(b).unwrap(), &original_b);
}

#[test]
fn invalid_reserved_settings_preserve_the_entire_previous_graph() {
    let (mut graph, a, _, sum) = fixture();
    apply(
        &mut graph,
        vec![
            set(sum, MATCH, json!(1)),
            set(sum, TRANSFORM, json!(4)),
            set(sum, WIRE, json!(2)),
        ],
    )
    .unwrap();
    let before = graph.clone();
    let bytes_before = serde_json::to_vec(&before).unwrap();
    let expected = vec![15., 23.];
    assert_eq!(numbers(&graph, sum), expected);

    let invalid = [
        (MATCH, json!(-1)),
        (MATCH, json!(3)),
        (MATCH, json!(0.5)),
        (TRANSFORM, json!(6)),
        (TRANSFORM, json!(0.5)),
        (WIRE, json!(-1)),
        (WIRE, json!(3)),
        (WIRE, json!(0.5)),
        ("__tree_port:missing", json!(1)),
        ("__wire:missing", json!(1)),
        (MATCH, json!("Shortest")),
        (TRANSFORM, json!("Reverse")),
        (WIRE, json!(true)),
        (WIRE, Json::Null),
    ];
    for (key, value) in invalid {
        let error = apply(
            &mut graph,
            vec![
                set(a, "start", json!(9)),
                set(sum, MATCH, json!(0)),
                set(sum, WIRE, json!(0)),
                set(sum, key, value),
            ],
        );
        assert!(error.is_err(), "{key} accepted an invalid value");
        assert_eq!(graph, before);
        assert_eq!(serde_json::to_vec(&graph).unwrap(), bytes_before);
        assert_eq!(numbers(&graph, sum), expected);
    }
}
