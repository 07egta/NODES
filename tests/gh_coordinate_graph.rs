use nodes::{
    graph_api::{self, Request},
    model::{Graph, NodeKind, Value},
    node_access::{self, InputAccess},
};

#[test]
fn quaternion_sample_graph_rotates_point_and_reports_euler_angles() {
    let request: Request =
        graph_api::parse_request(include_bytes!("../examples/interop/quaternion-slerp.json"))
            .unwrap();
    let mut graph = Graph::default();
    let aliases = graph_api::apply(&mut graph, &request).unwrap();
    let evaluation = graph_api::evaluate(&graph, &|| false).unwrap();
    assert!(!evaluation.cancelled);
    assert!(evaluation.outputs.values().all(Result::is_ok));
    for (alias, expected) in [
        ("rotated", [5. * 2.0_f64.sqrt(), 5. * 2.0_f64.sqrt(), 0.]),
        ("angles", [45., 0., 0.]),
    ] {
        let tree = evaluation.outputs[&aliases[alias]].as_ref().unwrap();
        let values: Vec<_> = tree.branches.values().flatten().collect();
        match values.as_slice() {
            [Value::Point(actual)] => {
                for j in 0..3 {
                    assert!((actual[j] - expected[j]).abs() < 1e-10);
                }
            }
            other => panic!("unexpected graph output: {other:?}"),
        }
    }
}

#[test]
fn quaternion_access_contract_and_stable_ids() {
    use NodeKind::*;
    assert_eq!(
        node_access::for_input(QuaternionSlerp, 0),
        Some(InputAccess::List)
    );
    assert_eq!(
        node_access::for_input(QuaternionSlerp, 1),
        Some(InputAccess::List)
    );
    assert_eq!(
        node_access::for_input(QuaternionSlerp, 2),
        Some(InputAccess::SingleItem)
    );
    assert!(!node_access::supports_item_matching(QuaternionSlerp));
    assert_eq!(
        serde_json::to_string(&QuaternionSlerp).unwrap(),
        "\"quaternion_slerp\""
    );
    let catalog = graph_api::catalog();
    assert!(catalog.nodes.iter().any(|n| n.kind == QuaternionSlerp));
}
