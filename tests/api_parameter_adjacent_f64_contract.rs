//! Exact binary64 boundary and ordered Set batch regressions for Graph API v1.
//! Ordinary scalar/JSON type coverage: #1733; reserved settings: #2006.
//! CLI diff bit readback: #1746. This fixture exercises the actual edit parser
//! and transaction at adjacent representable values, not the CLI diff.
use nodes::graph_api;
use nodes::model::{Graph, NodeId, NodeKind};
use serde_json::{Value as Json, json};

fn set(id: NodeId, key: &str, value: f64) -> Json {
    json!({"op": "set", "node": id.to_string(), "input": key, "value": value})
}

fn apply(graph: &mut Graph, edits: Vec<Json>) -> Result<(), String> {
    let bytes = serde_json::to_vec(&json!({"api_version": 1, "edits": edits})).unwrap();
    let request = graph_api::parse_request(&bytes)?;
    graph_api::apply(graph, &request)?;
    Ok(())
}

fn bits(graph: &Graph, id: NodeId, key: &str) -> u64 {
    graph.node(id).unwrap().params[key].to_bits()
}

fn snapshot(graph: &Graph) -> Vec<u8> {
    serde_json::to_vec(graph).unwrap()
}

#[test]
fn scalar_boundaries_accept_inside_and_reject_one_ulp_outside() {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let sibling = graph.add(NodeKind::Number, [100., 0.]).unwrap();
    apply(&mut graph, vec![set(sibling, "value", -0.0)]).unwrap();

    // Independent baseline limits from Number's declared metadata.
    let min = -1_000_000.0_f64;
    let max = 1_000_000.0_f64;
    for accepted in [min.next_up(), min, max.next_down(), max] {
        apply(&mut graph, vec![set(number, "value", accepted)]).unwrap();
        assert_eq!(bits(&graph, number, "value"), accepted.to_bits());
        assert_eq!(bits(&graph, sibling, "value"), (-0.0_f64).to_bits());
    }

    let before = snapshot(&graph);
    for rejected in [min.next_down(), max.next_up()] {
        // A preceding valid change must not escape the failed transaction.
        let error = apply(
            &mut graph,
            vec![set(sibling, "value", 0.0), set(number, "value", rejected)],
        )
        .unwrap_err();
        assert!(error.contains("outside its declared range"), "{error}");
        assert_eq!(snapshot(&graph), before);
        assert_eq!(bits(&graph, sibling, "value"), (-0.0_f64).to_bits());
    }
}

#[test]
fn integer_and_toggle_reject_adjacent_fractional_values_without_rounding() {
    let mut graph = Graph::default();
    let integer = graph.add(NodeKind::ParamInteger, [0., 0.]).unwrap();
    let toggle = graph.add(NodeKind::ParamToggle, [100., 0.]).unwrap();

    // Integer stores a signed Int32, as its evaluation does.
    let min = f64::from(i32::MIN);
    let max = f64::from(i32::MAX);
    apply(
        &mut graph,
        vec![set(integer, "value", min), set(toggle, "on", 0.0)],
    )
    .unwrap();
    assert_eq!(bits(&graph, integer, "value"), min.to_bits());
    apply(
        &mut graph,
        vec![set(integer, "value", max), set(toggle, "on", 1.0)],
    )
    .unwrap();
    assert_eq!(bits(&graph, integer, "value"), max.to_bits());
    assert_eq!(bits(&graph, toggle, "on"), 1.0_f64.to_bits());

    let before = snapshot(&graph);
    for (id, key, rejected) in [
        (integer, "value", min.next_up()),
        (integer, "value", min.next_down()),
        (integer, "value", max.next_down()),
        (integer, "value", max.next_up()),
        (toggle, "on", 0.0_f64.next_up()),
        (toggle, "on", 0.0_f64.next_down()),
        (toggle, "on", 1.0_f64.next_down()),
        (toggle, "on", 1.0_f64.next_up()),
    ] {
        let error = apply(
            &mut graph,
            vec![set(integer, "value", 7.0), set(id, key, rejected)],
        )
        .unwrap_err();
        assert!(error.contains("outside its declared range"), "{error}");
        assert_eq!(snapshot(&graph), before);
    }
}

#[test]
fn repeated_set_is_ordered_but_later_repair_cannot_hide_an_invalid_write() {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let toggle = graph.add(NodeKind::ParamToggle, [100., 0.]).unwrap();

    // Unlike duplicate connection edits, repeated valid parameter writes
    // execute in order; the final exact value is retained.
    apply(
        &mut graph,
        vec![
            set(number, "value", 12.0),
            set(number, "value", -0.0),
            set(toggle, "on", 1.0),
            set(toggle, "on", 0.0),
        ],
    )
    .unwrap();
    assert_eq!(bits(&graph, number, "value"), (-0.0_f64).to_bits());
    assert_eq!(bits(&graph, toggle, "on"), 0.0_f64.to_bits());

    let before = snapshot(&graph);
    let error = apply(
        &mut graph,
        vec![
            set(number, "value", 0.0),
            set(toggle, "on", 1.0_f64.next_up()),
            set(toggle, "on", 1.0),
        ],
    )
    .unwrap_err();
    assert!(error.contains("outside its declared range"), "{error}");
    assert_eq!(snapshot(&graph), before);
    assert_eq!(bits(&graph, number, "value"), (-0.0_f64).to_bits());

    apply(
        &mut graph,
        vec![set(number, "value", 2.5), set(toggle, "on", 1.0)],
    )
    .unwrap();
    assert_eq!(bits(&graph, number, "value"), 2.5_f64.to_bits());
    assert_eq!(bits(&graph, toggle, "on"), 1.0_f64.to_bits());
}
