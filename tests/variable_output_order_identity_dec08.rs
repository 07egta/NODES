//! Baseline output-order/identity audit on the pinned fixed-port main.
//! A dynamic per-instance output editor does not exist on this baseline.
//! These tests intentionally do not emulate an editor or introduce new port APIs.
//! Future editor implementations must preserve the exact (NodeId, PortId) route,
//! rather than reinterpreting an existing wire by its visual slot index.
use nodes::model::{DataType, Graph, NodeKind, Tree, Value};
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, PRIMARY_PORT, PortEvaluator, PortProject, PortRef, X_PORT,
    Y_PORT, Z_PORT, declared_outputs,
};
use nodes::persistence::Project;
use std::collections::BTreeSet;

fn make_point_route() -> (PortProject, u64, [u64; 4]) {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    for (name, value) in [("x", 11.), ("y", 29.), ("z", 73.)] {
        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert(name.into(), value);
    }
    let sinks =
        [0., 1., 2., 3.].map(|index| graph.add(NodeKind::Reroute, [400., index * 80.]).unwrap());
    let mut doc = PortProject::from_legacy(Project::new("output-order-identity", graph)).unwrap();
    for (port, sink) in [X_PORT, Y_PORT, Z_PORT, X_PORT].into_iter().zip(sinks) {
        doc.connect(PortRef { node: source, port }, sink, "value")
            .unwrap();
    }
    (doc, source, sinks)
}

#[test]
fn output_labels_and_declaration_order_are_not_route_identity() {
    let point = declared_outputs(NodeKind::Point);
    assert_eq!(
        point.iter().map(|p| p.id).collect::<Vec<_>>(),
        vec![PRIMARY_PORT, X_PORT, Y_PORT, Z_PORT]
    );
    assert_eq!(
        point.iter().map(|p| p.label).collect::<Vec<_>>(),
        vec!["Result", "X", "Y", "Z"]
    );
    assert_eq!(point[0].kind, DataType::Point);
    for output in &point[1..] {
        assert_eq!(output.kind, DataType::Number);
    }
    let dispatch = declared_outputs(NodeKind::SetDispatch);
    assert_eq!(
        dispatch.iter().map(|p| p.id).collect::<Vec<_>>(),
        vec![PRIMARY_PORT, DISPATCH_A_PORT, DISPATCH_B_PORT]
    );
    assert_eq!(
        dispatch.iter().map(|p| p.label).collect::<Vec<_>>(),
        vec!["Result", "A", "B"]
    );
    assert_eq!(
        dispatch.iter().map(|p| p.id).collect::<BTreeSet<_>>().len(),
        dispatch.len()
    );
    // This is a view-only reverse ordering, not an operation on the graph.
    // The same PortId must still denote the same conceptual output.
    let reversed = point
        .iter()
        .rev()
        .map(|p| (p.label, p.id))
        .collect::<Vec<_>>();
    assert_eq!(
        reversed,
        vec![
            ("Z", Z_PORT),
            ("Y", Y_PORT),
            ("X", X_PORT),
            ("Result", PRIMARY_PORT)
        ]
    );
}

#[test]
fn displayed_order_changes_cannot_move_existing_wires_to_siblings() {
    let (doc, source, sinks) = make_point_route();
    let expected = [X_PORT, Y_PORT, Z_PORT, X_PORT];
    let original_bytes = doc.encode().unwrap();
    assert_eq!(doc.wires.len(), expected.len());
    for (sink, port) in sinks.into_iter().zip(expected) {
        assert!(doc.wires.iter().any(|w| {
            w.to == sink && w.input == "value" && w.from == PortRef { node: source, port }
        }));
    }
    let declared = declared_outputs(NodeKind::Point);
    for visible in [
        declared.iter().collect::<Vec<_>>(),
        declared.iter().rev().collect::<Vec<_>>(),
    ] {
        assert_eq!(
            visible.iter().map(|p| p.id).collect::<BTreeSet<_>>().len(),
            4
        );
        for (sink, port) in sinks.into_iter().zip(expected) {
            assert!(visible.iter().any(|p| p.id == port));
            assert!(
                doc.wires
                    .iter()
                    .any(|w| w.to == sink && w.from.port == port)
            );
        }
    }
    assert_eq!(doc.encode().unwrap(), original_bytes);
    let reopened = PortProject::decode(&original_bytes).unwrap();
    assert_eq!(reopened.wires, doc.wires);
    let evaluated = PortEvaluator::default()
        .evaluate(&reopened, &[], &|| false)
        .unwrap();
    for (sink, value) in sinks.into_iter().zip([11., 29., 73., 11.]) {
        assert_eq!(
            evaluated.outputs[&PortRef::primary(sink)].as_ref().unwrap(),
            &Tree::single(Value::Number(value))
        );
    }
}

#[test]
fn unknown_added_port_is_rejected_without_reindexing_older_connections() {
    let (mut doc, source, sinks) = make_point_route();
    let initial = doc.encode().unwrap();
    let old = PortRef {
        node: source,
        port: Y_PORT,
    };
    let unknown = PortRef {
        node: source,
        port: 99,
    };
    let error = doc
        .replace_input_wire(Some(old), Some(unknown), sinks[1], "value")
        .unwrap_err();
    assert_eq!(error, "unknown source output port");
    assert_eq!(doc.encode().unwrap(), initial);
    assert_eq!(
        PortEvaluator::default()
            .evaluate(&doc, &[unknown], &|| false)
            .unwrap_err(),
        "unknown source output port"
    );
    // Removing only a wire does not mutate or retire the output declaration.
    assert!(
        doc.replace_input_wire(Some(old), None, sinks[1], "value")
            .unwrap()
    );
    assert_eq!(doc.wires.len(), 3);
    for (sink, port) in [sinks[0], sinks[2], sinks[3]]
        .into_iter()
        .zip([X_PORT, Z_PORT, X_PORT])
    {
        assert!(
            doc.wires
                .iter()
                .any(|wire| { wire.to == sink && wire.from == PortRef { node: source, port } })
        );
    }
    assert_eq!(
        declared_outputs(NodeKind::Point)
            .iter()
            .map(|p| p.id)
            .collect::<Vec<_>>(),
        vec![PRIMARY_PORT, X_PORT, Y_PORT, Z_PORT]
    );
}
