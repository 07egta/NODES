use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::session::{
    PortSession,
    wire_batch::{MAX_WIRE_BATCH_EDITS, WireBatchCommit, WireEdit, stage_wire_batch},
};
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT, Z_PORT,
};
use nodes::persistence::Project;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

fn edit(to: NodeId, input: &str, expected: Option<PortRef>, next: Option<PortRef>) -> WireEdit {
    WireEdit {
        to,
        input: input.into(),
        expected,
        next,
    }
}

fn xyz_fixture() -> (PortSession, [PortRef; 3], [NodeId; 2]) {
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
    let a = graph.add(NodeKind::Add, [0.; 2]).unwrap();
    let b = graph.add(NodeKind::Add, [0.; 2]).unwrap();
    for (axis, value) in [("x", 2.), ("y", 7.), ("z", 19.)] {
        graph
            .node_mut(point)
            .unwrap()
            .params
            .insert(axis.into(), value);
    }
    for node in [a, b] {
        graph
            .node_mut(node)
            .unwrap()
            .params
            .insert("b".into(), 100.);
    }
    let ports = [X_PORT, Y_PORT, Z_PORT].map(|port| PortRef { node: point, port });
    let mut doc = PortProject::from_legacy(Project::new("XYZ", graph)).unwrap();
    doc.connect(ports[0], a, "a").unwrap();
    let session = PortSession::open_tagged(&doc.encode().unwrap()).unwrap();
    (session, ports, [a, b])
}

fn numbers(session: &PortSession, nodes: [NodeId; 2]) -> [f64; 2] {
    let result = PortEvaluator::default()
        .evaluate_safe(session.document(), &[], &|| false)
        .unwrap();
    nodes.map(|node| {
        let tree = result.outputs[&PortRef::primary(node)].as_ref().unwrap();
        tree.branches.values().next().unwrap()[0].number().unwrap()
    })
}

#[test]
fn two_endpoint_edits_publish_together_and_restore_exact_bytes() {
    let (mut session, [x, y, z], [a, b]) = xyz_fixture();
    let before = session.encoded().to_vec();
    let lease = session.lease();
    let pending_gui = session.begin_wire(x).unwrap();
    let changes = [edit(a, "a", Some(x), Some(z)), edit(b, "a", None, Some(y))];
    let preview = session
        .prepare_wire_batch(&lease, &changes, &|| false)
        .unwrap();
    assert_eq!(preview.changes(), &changes);
    assert!(preview.requires_approval());
    assert_eq!(session.encoded(), before);
    assert_eq!(numbers(&session, [a, b]), [102., 100.]);
    assert!(!session.can_undo());
    assert_eq!(
        session.commit_wire_batch(preview, &|| false).unwrap(),
        WireBatchCommit {
            changed: 2,
            destructive: 1,
        }
    );
    assert_eq!(numbers(&session, [a, b]), [119., 107.]);
    assert!(!session.lease_is_current(&lease));
    assert!(session.finish_wire(pending_gui, b, "a").is_err());
    let after = session.encoded().to_vec();
    assert_eq!(session.document().wires[0].from, z);
    assert_eq!(session.document().wires[1].from, y);
    let reopened = PortSession::open_tagged(&after).unwrap();
    assert_eq!(reopened.encoded(), after);
    assert_eq!(numbers(&reopened, [a, b]), [119., 107.]);
    assert!(session.undo().unwrap());
    assert_eq!(session.encoded(), before);
    assert!(!session.can_undo());
    assert!(session.redo().unwrap());
    assert_eq!(session.encoded(), after);
    assert!(!session.can_redo());
}

#[test]
fn invalid_second_edit_noop_and_cancel_preserve_redo_and_current_lease() {
    let (mut session, [x, y, z], [a, b]) = xyz_fixture();
    let before = session.encoded().to_vec();
    let initial = [edit(a, "a", Some(x), Some(z)), edit(b, "a", None, Some(y))];
    let plan = session
        .prepare_wire_batch(&session.lease(), &initial, &|| false)
        .unwrap();
    session.commit_wire_batch(plan, &|| false).unwrap();
    let after = session.encoded().to_vec();
    assert!(session.undo().unwrap());
    let lease = session.lease();
    let first = edit(a, "a", Some(x), Some(z));
    for invalid in [
        edit(b, "a", Some(y), Some(z)),
        edit(b, "not_an_input", None, Some(y)),
        edit(
            b,
            "a",
            None,
            Some(PortRef {
                node: y.node,
                port: 999,
            }),
        ),
        edit(b, "a", None, Some(PortRef::primary(y.node))),
        edit(b, "a", None, Some(PortRef::primary(b))),
        edit(NodeId::MAX, "a", None, Some(y)),
        edit(a, "a", Some(x), Some(y)),
    ] {
        assert!(
            session
                .prepare_wire_batch(&lease, &[first.clone(), invalid], &|| false)
                .is_err()
        );
        assert_eq!(session.encoded(), before);
        assert!(session.can_redo());
        assert!(session.lease_is_current(&lease));
    }
    let too_many = vec![first; MAX_WIRE_BATCH_EDITS + 1];
    assert!(
        session
            .prepare_wire_batch(&lease, &too_many, &|| false)
            .is_err()
    );
    assert!(session.prepare_wire_batch(&lease, &[], &|| false).is_err());
    let calls = AtomicUsize::new(0);
    let cancel_during = || calls.fetch_add(1, Ordering::Relaxed) == 2;
    assert!(
        session
            .prepare_wire_batch(&lease, &initial, &cancel_during)
            .is_err()
    );
    let plan = session
        .prepare_wire_batch(&lease, &initial, &|| false)
        .unwrap();
    assert!(session.commit_wire_batch(plan, &|| true).is_err());
    let noop = [edit(a, "a", Some(x), Some(x)), edit(b, "a", None, None)];
    let plan = session
        .prepare_wire_batch(&lease, &noop, &|| false)
        .unwrap();
    assert!(plan.changes().is_empty());
    assert!(!plan.requires_approval());
    assert_eq!(
        session.commit_wire_batch(plan, &|| false).unwrap(),
        WireBatchCommit {
            changed: 0,
            destructive: 0,
        }
    );
    assert!(session.lease_is_current(&lease));
    assert_eq!(session.encoded(), before);
    assert!(session.redo().unwrap());
    assert_eq!(session.encoded(), after);
}

#[test]
fn competing_previews_and_aba_history_cannot_overwrite_current_edit() {
    let (mut session, [x, y, z], [a, b]) = xyz_fixture();
    let before = session.encoded().to_vec();
    let first = [edit(a, "a", Some(x), Some(z))];
    let other = [edit(b, "a", None, Some(y))];
    let lease = session.lease();
    let winner = session
        .prepare_wire_batch(&lease, &first, &|| false)
        .unwrap();
    let loser = session
        .prepare_wire_batch(&lease, &other, &|| false)
        .unwrap();
    let aba = session
        .prepare_wire_batch(&lease, &other, &|| false)
        .unwrap();
    session.commit_wire_batch(winner, &|| false).unwrap();
    let after = session.encoded().to_vec();
    assert!(session.commit_wire_batch(loser, &|| false).is_err());
    assert_eq!(session.encoded(), after);
    assert!(session.undo().unwrap());
    assert_eq!(session.encoded(), before);
    assert!(session.commit_wire_batch(aba, &|| false).is_err());
    let old = session
        .prepare_wire_batch(&session.lease(), &other, &|| false)
        .unwrap();
    let foreign = PortSession::open_tagged(&before).unwrap();
    let foreign_plan = foreign
        .prepare_wire_batch(&foreign.lease(), &other, &|| false)
        .unwrap();
    assert!(session.commit_wire_batch(foreign_plan, &|| false).is_err());
    session.reopen_tagged(&before).unwrap();
    assert!(session.commit_wire_batch(old, &|| false).is_err());
    assert_eq!(session.encoded(), before);
}

#[test]
fn final_topology_validation_allows_reversing_a_wire_without_intermediate_cycle() {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Add, [0.; 2]).unwrap();
    let b = graph.add(NodeKind::Add, [0.; 2]).unwrap();
    let a_port = PortRef::primary(a);
    let b_port = PortRef::primary(b);
    let mut doc = PortProject::from_legacy(Project::new("reverse", graph)).unwrap();
    doc.connect(a_port, b, "a").unwrap();
    let before = doc.encode().unwrap();
    let edits = [
        edit(a, "a", None, Some(b_port)),
        edit(b, "a", Some(a_port), None),
    ];
    let plan = stage_wire_batch(&doc, &edits, &|| false).unwrap();
    assert_eq!(doc.encode().unwrap(), before);
    assert!(plan.requires_approval());
    let candidate = plan.into_document();
    assert_eq!(candidate.wires.len(), 1);
    assert_eq!(candidate.wires[0].from, b_port);
    assert_eq!(candidate.wires[0].to, a);
}

#[test]
fn evaluation_error_rolls_back_other_valid_wires() {
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
    let add = graph.add(NodeKind::Add, [0.; 2]).unwrap();
    let divide = graph.add(NodeKind::Divide, [0.; 2]).unwrap();
    graph.node_mut(point).unwrap().params.insert("z".into(), 0.);
    graph
        .node_mut(divide)
        .unwrap()
        .params
        .insert("b".into(), 1.);
    let x = PortRef {
        node: point,
        port: X_PORT,
    };
    let z = PortRef {
        node: point,
        port: Z_PORT,
    };
    let doc = PortProject::from_legacy(Project::new("divide", graph)).unwrap();
    let before = doc.encode().unwrap();
    let session = PortSession::open_tagged(&before).unwrap();
    let edits = [
        edit(add, "a", None, Some(x)),
        edit(divide, "b", None, Some(z)),
    ];
    let error = session
        .prepare_wire_batch(&session.lease(), &edits, &|| false)
        .err()
        .unwrap();
    assert!(error.contains("candidate evaluation failed"), "{error}");
    assert_eq!(session.encoded(), before);
    assert!(!session.can_undo());
}

#[test]
fn dispatch_a_b_and_xyz_same_numeric_port_ids_are_not_interchangeable() {
    let mut graph = Graph::default();
    let list = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let pattern = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let dispatch = graph.add(NodeKind::SetDispatch, [0.; 2]).unwrap();
    let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
    let sa = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
    let sb = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
    let sx = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
    let tree = Tree {
        branches: BTreeMap::from([
            (
                vec![2, 3],
                vec![Value::Number(10.), Value::Number(20.), Value::Number(30.)],
            ),
            (vec![5], vec![]),
        ]),
    };
    graph.bake_node(list, &tree).unwrap();
    graph
        .bake_node(
            pattern,
            &Tree {
                branches: BTreeMap::from([(vec![0], vec![Value::Number(1.), Value::Number(0.)])]),
            },
        )
        .unwrap();
    graph
        .node_mut(point)
        .unwrap()
        .params
        .insert("x".into(), 91.);
    let a = PortRef {
        node: dispatch,
        port: DISPATCH_A_PORT,
    };
    let b = PortRef {
        node: dispatch,
        port: DISPATCH_B_PORT,
    };
    let x = PortRef {
        node: point,
        port: X_PORT,
    };
    assert_eq!(a.port, x.port);
    let mut doc = PortProject::from_legacy(Project::new("Dispatch", graph)).unwrap();
    doc.connect(PortRef::primary(list), dispatch, "list")
        .unwrap();
    doc.connect(PortRef::primary(pattern), dispatch, "pattern")
        .unwrap();
    let before = doc.encode().unwrap();
    let mut session = PortSession::open_tagged(&before).unwrap();
    let edits = [
        edit(sa, "value", None, Some(a)),
        edit(sb, "value", None, Some(b)),
        edit(sx, "value", None, Some(x)),
    ];
    let plan = session
        .prepare_wire_batch(&session.lease(), &edits, &|| false)
        .unwrap();
    assert!(!plan.requires_approval());
    session.commit_wire_batch(plan, &|| false).unwrap();
    let result = PortEvaluator::default()
        .evaluate_safe(session.document(), &[], &|| false)
        .unwrap();
    for (sink, expected) in [
        (sa, vec![Value::Number(10.), Value::Number(30.)]),
        (sb, vec![Value::Number(20.)]),
    ] {
        let tree = result.outputs[&PortRef::primary(sink)].as_ref().unwrap();
        assert_eq!(tree.branches[&vec![2, 3]], expected);
        assert!(tree.branches[&vec![5]].is_empty());
    }
    assert_eq!(
        result.outputs[&PortRef::primary(sx)].as_ref().unwrap(),
        &Tree::single(Value::Number(91.))
    );
    let after = session.encoded().to_vec();
    assert_eq!(PortSession::open_tagged(&after).unwrap().encoded(), after);
    assert!(session.undo().unwrap());
    assert_eq!(session.encoded(), before);
}

#[test]
fn untrusted_capability_policy_is_not_weakened() {
    let mut graph = Graph::default();
    graph.add(NodeKind::Script, [0.; 2]).unwrap();
    let target = graph.add(NodeKind::Add, [0.; 2]).unwrap();
    let doc = PortProject::from_legacy(Project::new("script", graph)).unwrap();
    let before = doc.encode().unwrap();
    let edits = [edit(target, "a", None, None)];
    assert!(stage_wire_batch(&doc, &edits, &|| false).is_err());
    assert_eq!(doc.encode().unwrap(), before);
}

#[test]
fn invalid_preimage_cannot_be_hidden_by_replacing_the_bad_wire() {
    let (session, [x, _, z], [a, _]) = xyz_fixture();
    let mut doc = session.document().clone();
    let bad = PortRef {
        node: x.node,
        port: u32::MAX,
    };
    doc.wires[0].from = bad;
    let old_wires = doc.wires.clone();
    let edits = [edit(a, "a", Some(bad), Some(z))];
    assert!(stage_wire_batch(&doc, &edits, &|| false).is_err());
    assert_eq!(doc.wires, old_wires);
}

#[test]
fn two_concurrent_senders_sharing_one_lease_get_one_serialized_commit() {
    use std::sync::{Barrier, mpsc};

    let (mut session, [x, y, z], [a, b]) = xyz_fixture();
    let before = session.encoded().to_vec();
    let lease = session.lease();
    let barrier = Barrier::new(2);
    let (tx, rx) = mpsc::channel();
    std::thread::scope(|scope| {
        for edit in [edit(a, "a", Some(x), Some(z)), edit(b, "a", None, Some(y))] {
            let tx = tx.clone();
            let lease = lease.clone();
            let barrier = &barrier;
            scope.spawn(move || {
                barrier.wait();
                tx.send((lease, edit)).unwrap();
            });
        }
    });

    // Both independent senders have submitted against the same epoch.
    // Only the exclusive document owner may prepare and publish.
    let mut committed = 0;
    let mut rejected = 0;
    for _ in 0..2 {
        let (lease, edit) = rx.recv().unwrap();
        match session.prepare_wire_batch(&lease, &[edit], &|| false) {
            Ok(plan) => {
                assert_eq!(
                    session.commit_wire_batch(plan, &|| false).unwrap().changed,
                    1
                );
                committed += 1;
            }
            Err(error) => {
                assert!(error.contains("stale edit session"));
                rejected += 1;
            }
        }
    }
    assert_eq!((committed, rejected), (1, 1));
    assert!(session.undo().unwrap());
    assert_eq!(session.encoded(), before);
    assert!(!session.can_undo());
}
