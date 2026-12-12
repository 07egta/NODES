//! Independent consumer of the pinned #1138 candidate, not an endpoint on main.
use nodes::ai_read::{Endpoint, NodeFilter, PageRequest, ReadError, Revision, Selection, Snapshot};
use nodes::model::{DataType, Graph, NodeKind};
use nodes::multi_port::{PortEvaluator, PortProject, PortRef, session::PortSession};
use nodes::persistence::Project;
use serde::Serialize;
use serde_json::{Value as Json, json};

fn wire<T: Serialize>(value: T) -> Json {
    serde_json::from_slice(&serde_json::to_vec(&value).unwrap()).unwrap()
}

fn endpoint(node: u64, port: u32) -> PortRef {
    PortRef { node, port }
}

fn rows(page: &Json) -> &[Json] {
    page["items"].as_array().unwrap()
}

fn routes(page: &Json) -> Vec<Json> {
    rows(page)
        .iter()
        .map(|row| json!([row["from"]["node"], row["from"]["port"], row["to"], row["input"]["text"]]))
        .collect()
}

fn parameters(page: &Json) -> Vec<Json> {
    rows(page)
        .iter()
        .map(|row| json!([row["key"]["text"], row["value"]]))
        .collect()
}

fn add_at(graph: &mut Graph, id: u64, kind: NodeKind) {
    graph.next_id = id;
    assert_eq!(graph.add(kind, [0.0; 2]).unwrap(), id);
}

#[test]
fn typed_read_contract_preserves_identity_routes_stored_values_and_document() {
    let mut graph = Graph::default();
    for (id, kind) in [
        (4, NodeKind::Point),
        (9, NodeKind::Point),
        (17, NodeKind::Add),
        (31, NodeKind::Add),
        (50, NodeKind::Number),
    ] {
        add_at(&mut graph, id, kind);
    }
    for (id, values) in [(4, [2.0, 7.0, 19.0]), (9, [-3.0, 11.0, 29.0])] {
        let node = graph.node_mut(id).unwrap();
        node.name = "同名の点".into();
        for (key, value) in ["x", "y", "z"].into_iter().zip(values) {
            node.params.insert(key.into(), value);
        }
    }
    for (id, values) in [(17, [101.0, 123.0]), (31, [99.0, -8.0])] {
        let node = graph.node_mut(id).unwrap();
        for (key, value) in ["a", "b"].into_iter().zip(values) {
            node.params.insert(key.into(), value);
        }
    }
    graph.node_mut(50).unwrap().params.insert("value".into(), 42.5);
    graph.nodes.reverse(); // Authored IDs must not become row offsets.
    let mut document = PortProject::from_legacy(Project::new("読取専用", graph)).unwrap();
    // Same port number on different nodes, different port on the same node.
    // Deliberately insert routes in a different order from the query result.
    document.connect(endpoint(4, 3), 31, "a").unwrap();
    document.connect(endpoint(9, 1), 17, "b").unwrap();
    document.connect(endpoint(4, 1), 17, "a").unwrap();
    let encoded = document.encode().unwrap();
    let session = PortSession::open_tagged(&encoded).unwrap();
    let lease = session.lease();
    let before = session.document().clone();
    let session_bytes = session.encoded().to_vec();

    let evaluation = PortEvaluator::default()
        .evaluate_safe(
            session.document(),
            &[endpoint(4, 1), endpoint(4, 2), endpoint(4, 3), endpoint(9, 1)],
            &|| false,
        )
        .unwrap();
    assert!(!evaluation.cancelled);
    assert!(evaluation.outputs.values().all(Result::is_ok));
    let outputs_before = evaluation.outputs.clone();
    let revision = Revision {
        session: "typed-graph-read".into(),
        sequence: 42,
    };
    let request: PageRequest = serde_json::from_value(json!({
        "revision":{"session":"typed-graph-read","sequence":"42"},
        "offset":0,"limit":64,"max_bytes":65536
    }))
    .unwrap();
    let snapshot = Snapshot::ports(
        revision.clone(),
        session.document(),
        &evaluation,
        Selection::default(),
    )
    .unwrap();
    let overview = wire(snapshot.overview());
    assert_eq!(overview["nodes"], 5);
    assert_eq!(overview["connections"], 3);

    let nodes = wire(snapshot.nodes(&request, &NodeFilter::default()).unwrap());
    let ids: Vec<_> = rows(&nodes).iter().map(|row| row["id"].clone()).collect();
    assert_eq!(ids, vec![json!("4"), json!("9"), json!("17"), json!("31"), json!("50")]);
    assert_eq!(rows(&nodes)[0]["name"]["text"], "同名の点");
    assert_eq!(rows(&nodes)[1]["name"]["text"], "同名の点");
    for (row, (incoming, outgoing)) in rows(&nodes).iter().zip([(0, 2), (0, 1), (2, 0), (1, 0), (0, 0)]) {
        assert_eq!(row["incoming"], incoming);
        assert_eq!(row["outgoing"], outgoing);
    }

    let links = wire(snapshot.connections(&request, None).unwrap());
    let mut actual = session.document().wires.iter().collect::<Vec<_>>();
    actual.sort_by_key(|wire| (wire.to, wire.input.as_str(), wire.from));
    let actual_routes: Vec<_> = actual.into_iter().map(|wire| {
        json!([wire.from.node.to_string(), wire.from.port, wire.to.to_string(), wire.input])
    }).collect();
    assert_eq!(routes(&links), actual_routes);
    assert_eq!(routes(&links), vec![
        json!(["4", 1, "17", "a"]),
        json!(["9", 1, "17", "b"]),
        json!(["4", 3, "31", "a"]),
    ]);
    assert_eq!(routes(&wire(snapshot.connections(&request, Some(4)).unwrap())), vec![
        json!(["4", 1, "17", "a"]),
        json!(["4", 3, "31", "a"]),
    ]);
    assert!(rows(&wire(snapshot.connections(&request, Some(50)).unwrap())).is_empty());

    // Independent literal expectations; stored fallback is not the wired value.
    let stored = [
        (4, vec![json!(["x", 2.0]), json!(["y", 7.0]), json!(["z", 19.0])]),
        (9, vec![json!(["x", -3.0]), json!(["y", 11.0]), json!(["z", 29.0])]),
        (17, vec![json!(["a", 101.0]), json!(["b", 123.0])]),
        (31, vec![json!(["a", 99.0]), json!(["b", -8.0])]),
        (50, vec![json!(["value", 42.5])]),
    ];
    for (id, expected) in &stored {
        let actual = session.document().project.graph.node(*id).unwrap();
        let actual_params: Vec<_> = actual.params.iter().map(|(key, value)| json!([key, value])).collect();
        assert_eq!(&actual_params, expected);
        let detail = wire(snapshot.node_detail(&revision, *id).unwrap());
        assert_eq!(detail["summary"]["id"], id.to_string());
        assert_eq!(detail["parameter_count"], expected.len());
        assert_eq!(detail["declared_output_count"], if *id == 4 || *id == 9 { 4 } else { 1 });
        let page = wire(snapshot.parameters(&request, *id).unwrap());
        assert_eq!(&parameters(&page), expected);
        assert_eq!(page["next_offset"], Json::Null);
    }
    let mut one = request.clone();
    one.limit = 1;
    let mut seen = Vec::new();
    loop {
        let page = snapshot.parameters(&one, 4).unwrap();
        seen.extend(parameters(&wire(&page)));
        match page.next_offset {
            Some(next) => {
                assert!(next > one.offset);
                one.offset = next;
            }
            None => break,
        }
    }
    assert_eq!(seen, stored[0].1);

    let left = wire(snapshot.outputs(&request, 4).unwrap());
    let right = wire(snapshot.outputs(&request, 9).unwrap());
    for (id, page) in [("4", &left), ("9", &right)] {
        let endpoints: Vec<_> = rows(page).iter().map(|row| row["endpoint"].clone()).collect();
        assert_eq!(endpoints, (0..4).map(|port| json!({"node":id,"port":port})).collect::<Vec<_>>());
    }
    assert_eq!(rows(&right)[2]["status"], "not_evaluated");
    assert_eq!(rows(&right)[2]["items"], Json::Null);
    assert_eq!(rows(&right)[3]["status"], "not_evaluated");

    // Compare actual existing numeric item reads with independently calculated values.
    for (node, port, value) in [(4, 1, 2.0), (4, 3, 19.0), (9, 1, -3.0), (17, 0, -1.0), (31, 0, 11.0)] {
        let endpoint = Endpoint { node, port };
        let branches = snapshot.branches(&request, endpoint).unwrap();
        assert_eq!(branches.items.len(), 1);
        let items = snapshot.items(&request, endpoint, &branches.items[0].path, Some(DataType::Number)).unwrap();
        assert_eq!(items.items.len(), 1);
        let reference = &items.items[0].reference;
        assert_eq!(reference.address.endpoint, endpoint);
        assert_eq!(snapshot.shape(reference, false, &|| false).unwrap().number, Some(value));
    }

    assert_eq!(snapshot.node_detail(&revision, 5).unwrap_err(), ReadError::MissingNode);
    assert_eq!(snapshot.parameters(&request, 5).unwrap_err(), ReadError::MissingNode);
    assert_eq!(snapshot.connections(&request, Some(5)).unwrap_err(), ReadError::MissingNode);
    assert_eq!(snapshot.branches(&request, Endpoint { node: 4, port: 99 }).unwrap_err(), ReadError::MissingOutput);
    let mut stale = request.clone();
    stale.revision.sequence -= 1;
    assert_eq!(snapshot.parameters(&stale, 4).unwrap_err(), ReadError::StaleRevision);

    // Read again after both accepted and rejected requests.
    assert_eq!(wire(snapshot.overview()), overview);
    assert_eq!(wire(snapshot.nodes(&request, &NodeFilter::default()).unwrap()), nodes);
    assert_eq!(wire(snapshot.connections(&request, None).unwrap()), links);
    assert_eq!(wire(snapshot.outputs(&request, 4).unwrap()), left);
    assert_eq!(wire(snapshot.outputs(&request, 9).unwrap()), right);
    for (id, expected) in &stored {
        assert_eq!(&parameters(&wire(snapshot.parameters(&request, *id).unwrap())), expected);
    }
    drop(snapshot);
    assert_eq!(session.document(), &before);
    assert_eq!(session.document().encode().unwrap(), session_bytes);
    assert_eq!(session.encoded(), session_bytes.as_slice());
    assert!(session.lease_is_current(&lease));
    assert!(!session.can_undo());
    assert!(!session.can_redo());
    assert_eq!(evaluation.outputs, outputs_before);
    assert_eq!(session.document().project.graph.nodes.len(), 5);
    assert_eq!(session.document().project.graph.next_id, 51);
}
