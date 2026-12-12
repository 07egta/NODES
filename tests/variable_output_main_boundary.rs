//! Main-branch negative compatibility fixture, not a dynamic-output implementation.
use nodes::model::{Graph, NodeKind};
use nodes::multi_port::{PortProject, PortRef, X_PORT, Y_PORT, Z_PORT, session::PortSession};
use nodes::persistence::Project;

fn endpoint(node: u64, port: u32) -> PortRef {
    PortRef { node, port }
}

fn fixture() -> (PortProject, [PortRef; 3], [u64; 3]) {
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let scalar = graph.add(NodeKind::Number, [0., 150.]).unwrap();
    let sinks = [
        graph.add(NodeKind::Add, [300., 0.]).unwrap(),
        graph.add(NodeKind::Add, [300., 150.]).unwrap(),
        graph.add(NodeKind::Add, [300., 300.]).unwrap(),
    ];
    let endpoints = [
        endpoint(point, X_PORT),
        endpoint(point, Z_PORT),
        PortRef::primary(scalar),
    ];
    let mut doc = PortProject::from_legacy(Project::new("fixed boundary", graph)).unwrap();
    for (from, to) in endpoints.into_iter().zip(sinks) {
        doc.connect(from, to, "a").unwrap();
    }
    (doc, endpoints, sinks)
}

#[test]
fn unavailable_output_edits_preserve_existing_wires_lease_and_redo() {
    let (doc, [x, z, scalar], [_, target, _]) = fixture();
    let mut session = PortSession::open_tagged(&doc.encode().unwrap()).unwrap();
    let original = session.encoded().to_vec();
    let y = endpoint(x.node, Y_PORT);
    let lease = session.lease();
    assert!(
        session
            .replace_input_wire(&lease, Some(z), Some(y), target, "a")
            .unwrap()
    );
    let changed = session.encoded().to_vec();
    assert!(session.undo().unwrap());
    let lease = session.lease();
    // An ID can be valid on another node kind without being valid on this one.
    for invalid in [endpoint(x.node, u32::MAX), endpoint(scalar.node, X_PORT)] {
        assert!(session.begin_wire(invalid).is_err());
        let error = session
            .replace_input_wire(&lease, Some(z), Some(invalid), target, "a")
            .unwrap_err();
        assert_eq!(error, "unknown source output port");
        assert_eq!(session.document().wires, doc.wires);
        assert_eq!(session.encoded(), original.as_slice());
        assert!(session.lease_is_current(&lease));
        assert!(!session.can_undo());
        assert!(session.can_redo());
    }
    assert!(session.redo().unwrap());
    assert_eq!(session.encoded(), changed.as_slice());
    let mut expected = doc.wires.clone();
    expected[1].from = y;
    assert_eq!(session.document().wires, expected);
}

#[test]
fn unsupported_declarations_and_unknown_endpoints_cannot_replace_open_document() {
    let (doc, _, _) = fixture();
    let mut session = PortSession::open_tagged(&doc.encode().unwrap()).unwrap();
    let original = session.encoded().to_vec();
    let lease = session.lease();
    let mut unknown_endpoint = serde_json::to_value(&doc).unwrap();
    unknown_endpoint["wires"][1]["from"]["port"] = serde_json::json!(u32::MAX);
    let bytes = serde_json::to_vec(&unknown_endpoint).unwrap();
    assert_eq!(
        PortProject::decode(&bytes).unwrap_err(),
        "unknown source output port"
    );
    assert!(session.reopen_tagged(&bytes).is_err());

    // A hypothetical declaration is not part of the version-2 tagged format.
    // Refuse rather than ignore it and silently interpret wires as fixed slots.
    let mut unsupported_schema = serde_json::to_value(&doc).unwrap();
    unsupported_schema["project"]["graph"]["nodes"][0]["output_declarations"] =
        serde_json::json!([{"id": 41, "label": "Extra"}]);
    let bytes = serde_json::to_vec(&unsupported_schema).unwrap();
    assert!(PortProject::decode(&bytes).is_err());
    assert!(session.reopen_tagged(&bytes).is_err());

    assert_eq!(session.document(), &doc);
    assert_eq!(session.encoded(), original.as_slice());
    assert!(session.lease_is_current(&lease));
    assert!(!session.can_undo());
    assert!(!session.can_redo());
}
