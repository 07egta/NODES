//! Main-branch negative controls for the existing fixed endpoint contract.
//! Future variable-output lifecycle cases are specified separately; these
//! tests do not pretend to execute a dynamic schema editor.
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::{
    PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT, Z_PORT, declared_outputs,
    session::PortSession,
};
use nodes::persistence::Project;

fn fixture() -> (PortProject, NodeId, [NodeId; 3]) {
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let sinks = [0., 160., 320.].map(|y| graph.add(NodeKind::Reroute, [320., y]).unwrap());
    for (key, number) in [("x", 11.), ("y", 29.), ("z", 73.)] {
        graph
            .node_mut(point)
            .unwrap()
            .params
            .insert(key.into(), number);
    }
    let project = Project::new("fixed port guard", graph);
    let mut doc = PortProject::from_legacy(project).unwrap();
    for (port, sink) in [X_PORT, Y_PORT, Z_PORT].into_iter().zip(sinks) {
        doc.connect(PortRef { node: point, port }, sink, "value")
            .unwrap();
    }
    (doc, point, sinks)
}

fn assert_values(doc: &PortProject, sinks: [NodeId; 3]) {
    let out = PortEvaluator::default()
        .evaluate(doc, &[], &|| false)
        .unwrap();
    for (sink, value) in sinks.into_iter().zip([11., 29., 73.]) {
        assert_eq!(
            out.outputs[&PortRef::primary(sink)].as_ref().unwrap(),
            &Tree::single(Value::Number(value))
        );
    }
}

#[test]
fn undeclared_ids_cannot_replace_a_live_wire_or_be_requested() {
    let (mut doc, point, sinks) = fixture();
    let bytes = doc.encode().unwrap();
    let y = PortRef {
        node: point,
        port: Y_PORT,
    };
    let ports = declared_outputs(NodeKind::Point);
    for port in [4, 17, u32::MAX] {
        assert!(!ports.iter().any(|p| p.id == port));
        let unknown = PortRef { node: point, port };
        assert_eq!(
            doc.replace_input_wire(Some(y), Some(unknown), sinks[1], "value")
                .unwrap_err(),
            "unknown source output port"
        );
        assert_eq!(
            PortEvaluator::default()
                .evaluate(&doc, &[unknown], &|| false)
                .unwrap_err(),
            "unknown source output port"
        );
        assert_eq!(doc.encode().unwrap(), bytes);
        assert_values(&doc, sinks);
    }
}

#[test]
fn forged_endpoints_and_unsupported_declarations_fail_closed() {
    let (doc, _, sinks) = fixture();
    let bytes = doc.encode().unwrap();
    for port in [4_u32, 17, u32::MAX] {
        let mut forged: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        forged["wires"][1]["from"]["port"] = port.into();
        let altered = serde_json::to_vec(&forged).unwrap();
        assert!(PortProject::decode(&altered).is_err());
        assert!(PortSession::open_tagged(&altered).is_err());
    }

    // A hypothetical dynamic schema must not be silently dropped by the v2
    // reader. This is intentionally NOT a proposed production field name.
    let mut forged: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    forged["audit_unsupported_output_declarations"] = serde_json::json!([17, 42]);
    assert!(PortProject::decode(&serde_json::to_vec(&forged).unwrap()).is_err());

    let reopened = PortProject::decode(&bytes).unwrap();
    assert_eq!(reopened.wires, doc.wires);
    assert_values(&reopened, sinks);
}

#[test]
fn invalid_output_gesture_preserves_pending_redo_and_live_routes() {
    let (doc, point, sinks) = fixture();
    let before = doc.encode().unwrap();
    let mut session = PortSession::open_tagged(&before).unwrap();
    let x = PortRef {
        node: point,
        port: X_PORT,
    };
    let y = PortRef {
        node: point,
        port: Y_PORT,
    };
    let unknown = PortRef {
        node: point,
        port: 17,
    };
    let lease = session.lease();
    assert!(
        session
            .replace_input_wire(&lease, Some(y), Some(x), sinks[1], "value")
            .unwrap()
    );
    let explicitly_rewired = session.encoded().to_vec();
    assert!(session.undo().unwrap());
    let lease = session.lease();
    assert!(session.can_redo());
    assert!(session.begin_wire(unknown).is_err());
    assert!(
        session
            .replace_input_wire(&lease, Some(y), Some(unknown), sinks[1], "value")
            .is_err()
    );
    assert!(session.lease_is_current(&lease));
    assert!(session.can_redo());
    assert!(!session.can_undo());
    assert_eq!(session.encoded(), before.as_slice());
    assert_values(session.document(), sinks);
    assert!(session.redo().unwrap());
    assert_eq!(session.encoded(), explicitly_rewired.as_slice());
    assert!(session.undo().unwrap());
    assert_values(session.document(), sinks);
}
