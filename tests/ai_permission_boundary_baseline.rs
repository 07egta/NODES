//! Audit the unguarded graph API boundary on main. This is NOT an AI grant.
use nodes::graph_api;

fn request(bytes: &[u8]) -> graph_api::Request {
    graph_api::parse_request(bytes).unwrap()
}

#[test]
fn rejected_mixed_destructive_batch_preserves_complete_graph() {
    let mut project = graph_api::build(&request(include_bytes!(
        "../examples/interop/ai-add.json"
    )))
    .unwrap();
    let before = serde_json::to_vec(&project).unwrap();
    for bytes in [
        br#"{"api_version":1,"edits":[{"op":"remove","node":"0"},{"op":"set","node":"0","input":"value","value":9}]}"#.as_slice(),
        br#"{"api_version":1,"edits":[{"op":"disconnect","to":"2","input":"a"},{"op":"connect","from":"missing","to":"2","input":"b"}]}"#.as_slice(),
        br#"{"api_version":1,"edits":[{"op":"set","node":"0","input":"value","value":9},{"op":"add","alias":"s","kind":"script","position":[0,0]}]}"#.as_slice(),
    ] {
        assert!(graph_api::apply(&mut project.graph, &request(bytes)).is_err());
        assert_eq!(serde_json::to_vec(&project).unwrap(), before);
    }
}

#[test]
fn raw_api_is_not_an_authorization_boundary() {
    // Positive control and known integration gap, not a security success:
    // the low-level API accepts a valid deletion without an approval token.
    let mut project = graph_api::build(&request(include_bytes!(
        "../examples/interop/ai-add.json"
    )))
    .unwrap();
    let before = serde_json::to_vec(&project).unwrap();
    let remove = request(br#"{"api_version":1,"edits":[{"op":"remove","node":"0"}]}"#);
    graph_api::apply(&mut project.graph, &remove).unwrap();
    assert!(project.graph.node(0).is_none());
    assert_ne!(serde_json::to_vec(&project).unwrap(), before);
}
