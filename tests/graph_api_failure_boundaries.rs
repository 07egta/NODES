//! Failure boundaries of the existing Graph API v1, not an MCP/session implementation.
use nodes::engine::Evaluation;
use nodes::graph_api::{self, Request};
use nodes::model::{Graph, NodeId, Value};
use serde_json::{Value as Json, json};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

const SEED: &str = r#"{
    "api_version": 1,
    "edits": [
        {"op":"add","alias":"numerator","kind":"number","position":[0,0]},
        {"op":"add","alias":"denominator","kind":"number","position":[0,100]},
        {"op":"add","alias":"quotient","kind":"divide","position":[200,0]},
        {"op":"add","alias":"dependent","kind":"add","position":[400,0]},
        {"op":"add","alias":"independent","kind":"number","position":[0,300]},
        {"op":"set","node":"numerator","input":"value","value":8},
        {"op":"set","node":"denominator","input":"value","value":2},
        {"op":"set","node":"dependent","input":"b","value":10},
        {"op":"set","node":"independent","input":"value","value":19},
        {"op":"connect","from":"numerator","to":"quotient","input":"a"},
        {"op":"connect","from":"denominator","to":"quotient","input":"b"},
        {"op":"connect","from":"quotient","to":"dependent","input":"a"}
    ]
}"#;

fn request(edits: &[Json]) -> Request {
    let bytes = serde_json::to_vec(&json!({"api_version": 1, "edits": edits})).unwrap();
    graph_api::parse_request(&bytes).unwrap()
}

fn seeded_graph() -> Graph {
    let mut graph = graph_api::build(&graph_api::parse_request(SEED.as_bytes()).unwrap())
        .unwrap()
        .graph;
    nodes::annotations::add_group(&mut graph, &[0, 1], "sources").unwrap();
    nodes::annotations::add_group(&mut graph, &[1], "denominator only").unwrap();
    nodes::annotations::add_note(&mut graph, "keep this note", [20., 40.]).unwrap();
    graph_api::validate_safe(&graph).unwrap();
    graph
}

fn assert_unchanged(actual: &Graph, expected: &Graph) {
    assert_eq!(actual, expected);
    // Graph equality alone cannot distinguish the sign bit of floating-point zero.
    assert_eq!(
        serde_json::to_vec(actual).unwrap(),
        serde_json::to_vec(expected).unwrap()
    );
}

fn assert_number(evaluation: &Evaluation, id: NodeId, expected: f64) {
    let tree = evaluation.outputs[&id].as_ref().unwrap();
    let values: Vec<_> = tree.branches.values().flatten().collect();
    assert_eq!(values, vec![&Value::Number(expected)], "node {id}");
}

fn valid_prefix() -> Vec<Json> {
    vec![
        json!({"op":"add","alias":"scratch","kind":"number","position":[600,100]}),
        json!({"op":"set","node":"scratch","input":"value","value":17}),
        json!({"op":"set","node":"0","input":"value","value":-0.0}),
        json!({"op":"move","node":"0","position":[55,-20]}),
        json!({"op":"disconnect","to":"3","input":"a"}),
        json!({"op":"remove","node":"1"}),
    ]
}

#[test]
fn every_successful_prefix_is_rolled_back_when_the_same_request_fails_late() {
    let before = seeded_graph();
    let edits = valid_prefix();
    for end in 0..=edits.len() {
        // Positive control: every prefix is legal on its own. A failure on the
        // negative path cannot merely be caused by an already-invalid prefix.
        let mut control = before.clone();
        graph_api::apply(&mut control, &request(&edits[..end])).unwrap();

        let mut failing = edits[..end].to_vec();
        failing.push(json!({"op":"move","node":"missing","position":[0,0]}));
        let mut actual = before.clone();
        let error = graph_api::apply(&mut actual, &request(&failing)).unwrap_err();
        assert_eq!(error, "unknown node alias", "prefix length {end}");
        assert_unchanged(&actual, &before);

        // A rejected add must not consume the next ID, nor poison a later retry.
        graph_api::apply(&mut actual, &request(&edits[..end])).unwrap();
        assert_unchanged(&actual, &control);
    }

    let mut committed = before.clone();
    let aliases = graph_api::apply(&mut committed, &request(&edits)).unwrap();
    assert_eq!(aliases["scratch"], before.next_id);
    assert_eq!(committed.next_id, before.next_id + 1);
    assert_eq!(committed.node(0).unwrap().position, [55., -20.]);
    assert_eq!(
        committed.node(0).unwrap().params["value"].to_bits(),
        (-0.0_f64).to_bits()
    );
    assert!(committed.node(1).is_none());
    assert!(!committed.node(2).unwrap().inputs.contains_key("b"));
    assert!(!committed.node(3).unwrap().inputs.contains_key("a"));
    assert_eq!(committed.groups.len(), 1);
    assert_eq!(committed.groups[0].nodes, vec![0]);
    assert_eq!(committed.notes, before.notes);
}

#[test]
fn earlier_successful_request_survives_later_failure_and_aliases_are_request_local() {
    let original = seeded_graph();
    let mut graph = original.clone();
    let first = request(&[
        json!({"op":"add","alias":"first","kind":"number","position":[600,0]}),
        json!({"op":"set","node":"first","input":"value","value":31}),
        json!({"op":"set","node":"0","input":"value","value":12}),
    ]);
    let id = graph_api::apply(&mut graph, &first).unwrap()["first"];
    let committed = graph.clone();
    assert_ne!(committed, original);
    assert_eq!(committed.node(id).unwrap().params["value"], 31.);

    let second = request(&[
        json!({"op":"set","node":"0","input":"value","value":4}),
        json!({"op":"remove","node":"first"}),
    ]);
    let error = graph_api::apply(&mut graph, &second).unwrap_err();
    assert_eq!(error, "unknown node alias");
    assert_unchanged(&graph, &committed);
    let evaluation = graph_api::evaluate(&graph, &|| false).unwrap();
    assert_number(&evaluation, 2, 6.);
    assert_number(&evaluation, 3, 16.);
    assert_number(&evaluation, id, 31.);

    // The stable native ID, unlike the alias, is valid in a new request.
    graph_api::apply(
        &mut graph,
        &request(&[json!({"op":"set","node":id.to_string(),"input":"value","value":32})]),
    )
    .unwrap();
    assert_eq!(graph.node(id).unwrap().params["value"], 32.);
}

#[test]
fn evaluation_failure_does_not_undo_a_successful_edit_or_mutate_the_graph() {
    let mut graph = seeded_graph();
    let before = graph.clone();
    let good = graph_api::evaluate(&graph, &|| false).unwrap();
    assert!(!good.cancelled);
    assert_number(&good, 2, 4.);
    assert_number(&good, 3, 14.);
    assert_number(&good, 4, 19.);
    assert_unchanged(&graph, &before);

    graph_api::apply(
        &mut graph,
        &request(&[json!({"op":"set","node":"1","input":"value","value":0})]),
    )
    .unwrap();
    let committed = graph.clone();
    assert_ne!(committed, before);
    let failed = graph_api::evaluate(&graph, &|| false).unwrap();
    assert!(!failed.cancelled);
    assert!(failed.outputs[&2].is_err());
    assert!(failed.outputs[&3].is_err());
    assert_number(&failed, 4, 19.);
    assert_unchanged(&graph, &committed);

    let rejected = request(&[
        json!({"op":"set","node":"1","input":"value","value":4}),
        json!({"op":"move","node":"missing","position":[0,0]}),
    ]);
    assert!(graph_api::apply(&mut graph, &rejected).is_err());
    assert_unchanged(&graph, &committed);
    assert!(graph_api::evaluate(&graph, &|| false).unwrap().outputs[&2].is_err());

    graph_api::apply(
        &mut graph,
        &request(&[json!({"op":"set","node":"1","input":"value","value":4})]),
    )
    .unwrap();
    let repaired = graph_api::evaluate(&graph, &|| false).unwrap();
    assert!(!repaired.cancelled);
    assert_number(&repaired, 2, 2.);
    assert_number(&repaired, 3, 12.);
    assert_number(&repaired, 4, 19.);
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "nodes-graph-api-failure-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("create fixture directory: {error}"),
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn build_file_keeps_existing_bytes_and_does_not_publish_new_file_on_failure() {
    let dir = Scratch::new();
    let input = dir.0.join("request.json");
    let destination = dir.0.join("existing.morph");
    let absent = dir.0.join("absent.morph");
    fs::write(&input, SEED).unwrap();
    graph_api::build_file(&input, &destination).unwrap();
    let before = fs::read(&destination).unwrap();
    let original = graph_api::load_safe(&destination).unwrap();

    for (edit, expected_error) in [
        (
            json!({"op":"move","node":"missing","position":[0,0]}),
            "unknown node alias",
        ),
        (
            json!({"op":"set","node":"denominator","input":"value","value":0}),
            "graph evaluation failed:",
        ),
    ] {
        let mut body: Json = serde_json::from_str(SEED).unwrap();
        body["edits"].as_array_mut().unwrap().push(edit);
        fs::write(&input, serde_json::to_vec(&body).unwrap()).unwrap();

        for target in [&destination, &absent] {
            let error = graph_api::build_file(&input, target).unwrap_err();
            assert!(error.starts_with(expected_error), "{error}");
            assert_eq!(fs::read(&destination).unwrap(), before);
            assert!(!absent.exists());
            assert_unchanged(
                &graph_api::load_safe(&destination).unwrap().graph,
                &original.graph,
            );
        }
    }

    // Successful retry can publish a new artifact; absent above was not a
    // permissions/path error. The existing destination remains unchanged.
    fs::write(&input, SEED).unwrap();
    graph_api::build_file(&input, &absent).unwrap();
    assert_unchanged(
        &graph_api::load_safe(&absent).unwrap().graph,
        &original.graph,
    );
    assert_eq!(fs::read(&destination).unwrap(), before);
}
