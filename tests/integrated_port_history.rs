//! Cross-operation history regression on the existing tagged-session adapter.
use nodes::{
    annotations,
    graph_clipboard::PortClipboard,
    model::{Graph, NodeId, NodeKind, Value},
    multi_port::{
        PortEvaluator, PortProject, PortRef, Wire, X_PORT, Y_PORT, Z_PORT, session::PortSession,
    },
    persistence::Project,
};
use std::collections::BTreeSet;

fn fixture() -> PortProject {
    let mut graph = Graph::default();
    let p = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let x = graph.add(NodeKind::Add, [10., 0.]).unwrap();
    let z = graph.add(NodeKind::Add, [20., 0.]).unwrap();
    assert_eq!([p, x, z], [0, 1, 2]);
    for (axis, value) in [("x", 2.), ("y", 7.), ("z", 19.)] {
        graph.node_mut(p).unwrap().params.insert(axis.into(), value);
    }
    for id in [x, z] {
        graph.node_mut(id).unwrap().params.insert("b".into(), 100.);
    }
    annotations::add_group(&mut graph, &[p, x, z], "XYZ").unwrap();
    let mut document = PortProject::from_legacy(Project::new("atomic history", graph)).unwrap();
    document
        .connect(
            PortRef {
                node: p,
                port: Z_PORT,
            },
            z,
            "a",
        )
        .unwrap();
    document
        .connect(
            PortRef {
                node: p,
                port: X_PORT,
            },
            x,
            "a",
        )
        .unwrap();
    document
}

fn check(session: &PortSession, expected: &[u8]) {
    assert_eq!(session.encoded(), expected);
    assert_eq!(session.document().encode().unwrap(), expected);
    assert_eq!(PortProject::decode(expected).unwrap(), *session.document());
}

fn check_value(session: &PortSession, id: NodeId, expected: f64) {
    let key = PortRef::primary(id);
    let result = PortEvaluator::default()
        .evaluate(session.document(), &[key], &|| false)
        .unwrap();
    assert_eq!(
        result.outputs[&key].as_ref().unwrap().branches[&vec![0]],
        vec![Value::Number(expected)]
    );
}

#[test]
fn tagged_copy_disconnect_delete_and_history_are_atomic_for_100_cycles() {
    let original = fixture();
    let initial = original.encode().unwrap();
    let selection = BTreeSet::from([0, 1, 2]);
    let clipboard = PortClipboard::capture(&original, &selection).unwrap();
    let mut session = PortSession::open_tagged(&initial).unwrap();
    for _ in 0..100 {
        let copied = session
            .duplicate_nodes(&session.lease(), &selection, [30., 40.])
            .unwrap();
        assert_eq!(copied, BTreeSet::from([3, 4, 5]));
        let duplicate = session.encoded().to_vec();
        let routes = &session.document().wires;
        assert_eq!(&routes[..2], original.wires.as_slice());
        assert_eq!(
            routes[2],
            Wire {
                from: PortRef {
                    node: 3,
                    port: Z_PORT,
                },
                to: 5,
                input: "a".into(),
            }
        );
        assert_eq!(
            routes[3],
            Wire {
                from: PortRef {
                    node: 3,
                    port: X_PORT,
                },
                to: 4,
                input: "a".into(),
            }
        );
        assert_eq!(
            session.document().project.graph.groups[1].nodes,
            vec![3, 4, 5]
        );
        check_value(&session, 4, 102.);
        check_value(&session, 5, 119.);
        let stale = session.lease();
        assert!(
            session
                .replace_input_wire(
                    &stale,
                    Some(PortRef {
                        node: 3,
                        port: Z_PORT,
                    }),
                    None,
                    5,
                    "a",
                )
                .unwrap()
        );
        let disconnected = session.encoded().to_vec();
        assert_eq!(session.document().wires.len(), 3);
        assert_eq!(session.document().wires[2].to, 4);
        check_value(&session, 5, 100.);
        assert!(
            session
                .delete_nodes(&session.lease(), &BTreeSet::from([3]))
                .unwrap()
        );
        let deleted = session.encoded().to_vec();
        assert_eq!(session.document().wires, original.wires);
        assert_eq!(session.document().project.graph.groups[1].nodes, vec![4, 5]);
        check_value(&session, 4, 100.);
        for state in [&disconnected, &duplicate, &initial] {
            assert!(session.undo().unwrap());
            check(&session, state);
        }
        assert!(!session.undo().unwrap());
        assert!(session.delete_nodes(&stale, &selection).is_err());
        assert!(session.can_redo());
        let fresh = session.lease();
        assert!(!session.delete_nodes(&fresh, &BTreeSet::from([99])).unwrap());
        assert!(session.lease_is_current(&fresh));
        assert!(session.can_redo());
        for state in [&duplicate, &disconnected, &deleted] {
            assert!(session.redo().unwrap());
            check(&session, state);
        }
        assert!(!session.redo().unwrap());
        for _ in 0..3 {
            assert!(session.undo().unwrap());
        }
        check(&session, &initial);
        // A successful new edit invalidates the old branch; captured source
        // and destination stay independent despite overlapping numeric IDs.
        assert_eq!(
            session
                .paste_nodes(&session.lease(), &clipboard, [60., 80.])
                .unwrap(),
            BTreeSet::from([3, 4, 5])
        );
        assert!(!session.can_redo());
        check_value(&session, 4, 102.);
        check_value(&session, 5, 119.);
        assert!(session.undo().unwrap());
        check(&session, &initial);
    }
    assert_eq!(original.encode().unwrap(), initial);
}

#[test]
fn failed_tagged_paste_preserves_redo_and_lease() {
    let mut target = fixture();
    // The two existing secondary ports need two transient adapter IDs.
    // Three fresh authored nodes must still fail before publication.
    target.project.graph.next_id = NodeId::MAX - 2;
    let initial = target.encode().unwrap();
    let mut session = PortSession::open_tagged(&initial).unwrap();
    let z = PortRef {
        node: 0,
        port: Z_PORT,
    };
    let y = PortRef {
        node: 0,
        port: Y_PORT,
    };
    assert!(
        session
            .replace_input_wire(&session.lease(), Some(z), Some(y), 2, "a")
            .unwrap()
    );
    let after = session.encoded().to_vec();
    assert!(session.undo().unwrap());
    let lease = session.lease();
    let clipboard = PortClipboard::capture(&fixture(), &BTreeSet::from([0, 1, 2])).unwrap();
    assert!(session.paste_nodes(&lease, &clipboard, [0.; 2]).is_err());
    check(&session, &initial);
    assert!(session.lease_is_current(&lease));
    assert!(!session.can_undo());
    assert!(session.redo().unwrap());
    check(&session, &after);
}

#[test]
fn tagged_cross_document_paste_undo_keeps_colliding_destination_ids() {
    let source = fixture();
    let source_bytes = source.encode().unwrap();
    let clipboard = PortClipboard::capture(&source, &BTreeSet::from([0, 1, 2])).unwrap();
    for value in [41., 83.] {
        let mut target = fixture();
        target.project.name = format!("destination {value}");
        target
            .project
            .graph
            .node_mut(0)
            .unwrap()
            .params
            .insert("x".into(), value);
        let before = target.encode().unwrap();
        let mut session = PortSession::open_tagged(&before).unwrap();
        let ids = session
            .paste_nodes(&session.lease(), &clipboard, [100., 0.])
            .unwrap();
        assert_eq!(ids, BTreeSet::from([3, 4, 5]));
        check_value(&session, 1, 100. + value);
        check_value(&session, 4, 102.);
        check_value(&session, 5, 119.);
        let after = session.encoded().to_vec();
        assert!(session.undo().unwrap());
        check(&session, &before);
        assert!(session.redo().unwrap());
        check(&session, &after);
        assert_eq!(source.encode().unwrap(), source_bytes);
    }
}
