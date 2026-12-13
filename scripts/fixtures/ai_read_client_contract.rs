// Independent client-side contract test. Copied into the pinned candidate's
// tests directory by CI, never compiled as a test against main.
use nodes::ai_read::{Endpoint, ItemAddress, NodeFilter, PageRequest, ReadError, Revision, Selection, ShapeRef, Snapshot};
use nodes::graph_api;
use nodes::model::{Graph, NodeKind};
use nodes::persistence::{Project, encode_normal_copy};
use serde::Serialize;
use serde_json::{Value, json};

fn wire<T: Serialize>(value: T) -> Value {
    serde_json::from_slice(&serde_json::to_vec(&value).unwrap()).unwrap()
}

fn number_near(value: &Value, expected: f64) {
    let number = value.as_f64().expect("missing numeric measurement");
    assert!((number - expected).abs() < 1e-8, "{number} != {expected}");
}

#[test]
fn external_consumer_reads_real_project_without_mutation() {
    let mut graph = Graph::default();
    let width = graph.add(NodeKind::Number, [0.0, 0.0]).unwrap();
    let body = graph.add(NodeKind::Box, [200.0, 0.0]).unwrap();
    let point = graph.add(NodeKind::Point, [200.0, 200.0]).unwrap();
    graph.node_mut(width).unwrap().params.insert("value".into(), 6.0);
    graph.node_mut(body).unwrap().params.insert("depth".into(), 10.0);
    graph.node_mut(body).unwrap().params.insert("height".into(), 14.0);
    graph.node_mut(point).unwrap().name = "基準点".into();
    graph.connect(width, body, "width").unwrap();
    let mut project = Project::new("読み取り契約", graph);
    project.pan = [12.0, 34.0];
    project.controls.push(width);
    let before = encode_normal_copy(&project).unwrap();
    let evaluation = graph_api::evaluate(&project.graph, &|| false).unwrap();
    assert!(!evaluation.cancelled);
    assert_eq!(evaluation.outputs.len(), 3);
    assert!(evaluation.outputs.values().all(Result::is_ok));

    let revision = Revision {
        session: "client-fixture".to_owned(),
        sequence: 9_007_199_254_740_993,
    };
    let mut selection = Selection::default();
    selection.nodes.insert(point);
    selection.items.insert(ItemAddress {
        endpoint: Endpoint::primary(body),
        path: vec![0],
        item: 0,
    });
    let snapshot = Snapshot::legacy(revision.clone(), &project.graph, &evaluation, selection).unwrap();
    // Requests are reconstructed from JSON, not shared Rust-only references.
    let request: PageRequest = serde_json::from_value(json!({
        "revision": {"session": "client-fixture", "sequence": "9007199254740993"},
        "offset": 0, "limit": 64, "max_bytes": 65536
    })).unwrap();
    let overview = wire(snapshot.overview());
    assert_eq!(overview["revision"], json!({"session":"client-fixture","sequence":"9007199254740993"}));
    assert_eq!(overview["nodes"], 3);
    assert_eq!(overview["connections"], 1);
    assert_eq!(overview["selected_nodes"], 2);
    assert_eq!(overview["selected_items"], 1);
    assert_eq!(overview["length_unit"], "mm");
    assert_eq!(overview["failed_ports"], 0);
    let nodes = wire(snapshot.nodes(&request, &NodeFilter::default()).unwrap());
    assert_eq!(nodes["revision"], overview["revision"]);
    assert_eq!(nodes["next_offset"], Value::Null);
    let rows = nodes["items"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    for (row, id, selected) in [( &rows[0], width, false), (&rows[1], body, true), (&rows[2], point, true)] {
        assert_eq!(row["id"], id.to_string());
        assert_eq!(row["selected"], selected);
        assert_eq!(row["status"], "available");
    }
    assert_eq!(rows[2]["name"]["text"], "基準点");
    let selected_filter: NodeFilter = serde_json::from_value(json!({"selected":true})).unwrap();
    let selected = wire(snapshot.nodes(&request, &selected_filter).unwrap());
    assert_eq!(selected["items"], json!([rows[1], rows[2]]));
    let links = wire(snapshot.connections(&request, None).unwrap());
    assert_eq!(links["items"][0]["from"]["node"], width.to_string());
    assert_eq!(links["items"][0]["to"], body.to_string());
    assert_eq!(links["items"][0]["input"]["text"], "width");
    let selected_items = wire(snapshot.selected_items(&request).unwrap());
    assert_eq!(selected_items["items"].as_array().unwrap().len(), 1);
    let item = &selected_items["items"][0];
    assert_eq!(item["selected"], true);
    assert_eq!(item["kind"], "Mesh");
    assert_eq!(item["reference"]["address"]["endpoint"]["node"], body.to_string());
    assert_eq!(item["reference"]["address"]["path"], json!([0]));
    let reference: ShapeRef = serde_json::from_value(item["reference"].clone()).unwrap();
    let lightweight = wire(snapshot.shape(&reference, false, &|| false).unwrap());
    assert_eq!(lightweight["reference"], item["reference"]);
    assert_eq!(lightweight["bounds"]["value"], json!([[-3.0,-5.0,0.0],[3.0,5.0,14.0]]));
    assert_eq!(lightweight["volume"]["quality"], "unknown");
    assert_eq!(lightweight["volume"]["value"], Value::Null);
    let measured = wire(snapshot.shape(&reference, true, &|| false).unwrap());
    assert_eq!(measured["reference"], item["reference"]);
    assert_eq!(measured["selected"], true);
    assert_eq!(measured["area_unit"], "mm2");
    assert_eq!(measured["volume_unit"], "mm3");
    number_near(&measured["area"]["value"], 568.0);
    number_near(&measured["volume"]["value"], 840.0);
    assert_eq!(measured["volume"]["quality"], "approximate");
    assert_eq!(measured["topology"]["closed"], true);
    assert_eq!(measured["analysis_error"], Value::Null);
    let mut stale = reference.clone();
    stale.revision.sequence -= 1;
    assert_eq!(snapshot.shape(&stale, true, &|| false).unwrap_err(), ReadError::StaleRevision);
    assert_eq!(snapshot.shape(&reference, true, &|| true).unwrap_err(), ReadError::Cancelled);

    // Cross-endpoint consistency and read-after-read stability, including
    // successful and rejected queries. The native codec is not changed.
    assert_eq!(wire(snapshot.overview()), overview);
    assert_eq!(wire(snapshot.nodes(&request, &NodeFilter::default()).unwrap()), nodes);
    assert_eq!(wire(snapshot.connections(&request, None).unwrap()), links);
    assert_eq!(wire(snapshot.selected_items(&request).unwrap()), selected_items);
    assert_eq!(wire(snapshot.shape(&reference, true, &|| false).unwrap()), measured);
    drop(snapshot);
    assert_eq!(encode_normal_copy(&project).unwrap(), before);
    assert_eq!(evaluation.outputs.len(), 3);
}
