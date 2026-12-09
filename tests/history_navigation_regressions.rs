//! Independent before/after snapshots for desktop and typed-port history.
use nodes::annotations;
use nodes::model::{Graph, NodeKind};
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, PortProject, PortRef, Wire, X_PORT, Y_PORT, Z_PORT,
    session::PortSession,
};
use nodes::persistence::{History, Project};
use std::collections::BTreeSet;

fn snapshot(project: &Project) -> Vec<u8> {
    serde_json::to_vec(project).unwrap()
}

fn record(
    history: &mut History,
    project: &mut Project,
    states: &mut Vec<Vec<u8>>,
    edit: impl FnOnce(&mut Project),
) {
    history.checkpoint(project);
    edit(project);
    project.validate().unwrap();
    let state = snapshot(project);
    assert_ne!(&state, states.last().unwrap());
    states.push(state);
}

#[test]
fn desktop_history_restores_each_operation_and_exact_serialized_state() {
    let mut project = Project::new("history", Graph::default());
    let mut history = History::default();
    let mut states = vec![snapshot(&project)];
    record(&mut history, &mut project, &mut states, |p| {
        assert_eq!(p.graph.add(NodeKind::Number, [0., 0.]).unwrap(), 0);
    });
    record(&mut history, &mut project, &mut states, |p| {
        assert_eq!(p.graph.add(NodeKind::Reroute, [100., 0.]).unwrap(), 1);
    });
    record(&mut history, &mut project, &mut states, |p| {
        p.graph.connect(0, 1, "value").unwrap();
    });
    record(&mut history, &mut project, &mut states, |p| {
        p.graph.node_mut(0).unwrap().position = [40., 50.];
    });
    record(&mut history, &mut project, &mut states, |p| {
        p.graph
            .node_mut(0)
            .unwrap()
            .params
            .insert("value".into(), 1.25);
    });
    record(&mut history, &mut project, &mut states, |p| {
        p.graph
            .node_mut(0)
            .unwrap()
            .params
            .insert("value".into(), 0.);
    });
    record(&mut history, &mut project, &mut states, |p| {
        p.graph
            .node_mut(0)
            .unwrap()
            .params
            .insert("value".into(), -0.);
    });
    record(&mut history, &mut project, &mut states, |p| {
        annotations::add_group(&mut p.graph, &[0, 1], "original").unwrap();
    });
    record(&mut history, &mut project, &mut states, |p| {
        p.graph.groups[0].name = "renamed".into();
        p.graph.groups[0].color = [17, 32, 95];
        p.graph.node_mut(0).unwrap().position = [60., 80.];
        p.graph.node_mut(1).unwrap().position = [120., 30.];
    });
    record(&mut history, &mut project, &mut states, |p| {
        p.graph.disconnect(1, "value");
    });
    record(&mut history, &mut project, &mut states, |p| {
        p.graph.connect(0, 1, "value").unwrap();
    });
    record(&mut history, &mut project, &mut states, |p| {
        p.graph.remove_nodes_checked(&BTreeSet::from([0])).unwrap();
        annotations::prune(&mut p.graph);
        assert!(p.graph.node(1).unwrap().inputs.is_empty());
        assert_eq!(p.graph.groups[0].nodes, vec![1]);
    });
    record(&mut history, &mut project, &mut states, |p| {
        assert_eq!(annotations::ungroup(&mut p.graph, &[1]), 1);
    });
    record(&mut history, &mut project, &mut states, |p| {
        assert_eq!(p.graph.add(NodeKind::Number, [5., 5.]).unwrap(), 2);
    });

    for (index, expected) in states[..states.len() - 1].iter().enumerate().rev() {
        assert!(history.undo(&mut project), "undo to step {index}");
        assert_eq!(&snapshot(&project), expected, "undo to step {index}");
        project.validate().unwrap();
    }
    assert!(!history.undo(&mut project));
    for (index, expected) in states.iter().enumerate().skip(1) {
        assert!(history.redo(&mut project), "redo to step {index}");
        assert_eq!(&snapshot(&project), expected, "redo to step {index}");
        project.validate().unwrap();
    }
    assert!(!history.redo(&mut project));
}

fn assert_port_state(session: &PortSession, expected: &PortProject) {
    assert_eq!(session.document(), expected);
    assert_eq!(session.encoded(), expected.encode().unwrap().as_slice());
    assert_eq!(PortProject::decode(session.encoded()).unwrap(), *expected);
}

#[test]
fn typed_history_keeps_endpoint_identity_wire_order_and_disconnected_input() {
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let dispatch = graph.add(NodeKind::SetDispatch, [0., 100.]).unwrap();
    let x_sink = graph.add(NodeKind::Reroute, [150., 0.]).unwrap();
    let z_sink = graph.add(NodeKind::Reroute, [150., 100.]).unwrap();
    let a_sink = graph.add(NodeKind::Reroute, [150., 200.]).unwrap();
    let b_sink = graph.add(NodeKind::Reroute, [150., 300.]).unwrap();
    let x = PortRef {
        node: point,
        port: X_PORT,
    };
    let y = PortRef {
        node: point,
        port: Y_PORT,
    };
    let z = PortRef {
        node: point,
        port: Z_PORT,
    };
    let a = PortRef {
        node: dispatch,
        port: DISPATCH_A_PORT,
    };
    let b = PortRef {
        node: dispatch,
        port: DISPATCH_B_PORT,
    };
    assert_eq!(y.port, b.port);
    assert_ne!(y, b);

    let mut expected = PortProject::from_legacy(Project::new("ports", graph)).unwrap();
    for (source, sink) in [(x, x_sink), (z, z_sink), (a, a_sink), (b, b_sink)] {
        expected.connect(source, sink, "value").unwrap();
    }
    let mut session = PortSession::open_tagged(&expected.encode().unwrap()).unwrap();
    let mut states = vec![expected.clone()];
    for (sink, old, new) in [
        (z_sink, Some(z), Some(y)),
        (b_sink, Some(b), None),
        (b_sink, None, Some(b)),
    ] {
        let lease = session.lease();
        assert!(
            session
                .replace_input_wire(&lease, old, new, sink, "value")
                .unwrap()
        );
        // The reference transition is independent of the history and route API.
        let index = expected.wires.iter().position(|wire| wire.to == sink);
        match (index, new) {
            (Some(index), Some(from)) => expected.wires[index].from = from,
            (Some(index), None) => {
                expected.wires.remove(index);
            }
            (None, Some(from)) => expected.wires.push(Wire {
                from,
                to: sink,
                input: "value".into(),
            }),
            (None, None) => panic!("fixture must edit an input"),
        }
        assert_port_state(&session, &expected);
        states.push(expected.clone());
    }
    let stale = session.lease();
    for expected in states[..states.len() - 1].iter().rev() {
        assert!(session.undo().unwrap());
        assert_port_state(&session, expected);
    }
    assert!(!session.undo().unwrap());
    assert!(
        session
            .replace_input_wire(&stale, Some(z), Some(y), z_sink, "value")
            .is_err()
    );
    assert_port_state(&session, &states[0]);
    for expected in states.iter().skip(1) {
        assert!(session.redo().unwrap());
        assert_port_state(&session, expected);
    }
    assert!(!session.redo().unwrap());
}
