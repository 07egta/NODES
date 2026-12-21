//! Real-channel and evaluator regressions for issue #1390.
//! The harness forces a late publication after the worker's last revision check;
//! it is not a test of the private GUI Worker or of GPU execution.
use nodes::engine::Evaluator;
use nodes::latest_channel;
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::multi_port::{PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT, Z_PORT};
use nodes::persistence::Project;
use std::sync::{
    Arc,
    atomic::{AtomicU64, AtomicUsize, Ordering},
    mpsc,
};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(30);

fn graph(value: f64) -> Graph {
    let mut g = Graph::default();
    let source = g.add(NodeKind::Number, [0., 0.]).unwrap();
    g.node_mut(source)
        .unwrap()
        .params
        .insert("value".into(), value);
    for i in 0..16 {
        let sink = g.add(NodeKind::Add, [200., i as f32 * 80.]).unwrap();
        g.node_mut(sink)
            .unwrap()
            .params
            .insert("b".into(), f64::from(i));
        g.connect(source, sink, "a").unwrap();
    }
    // An independent node must remain reusable across revisions.
    let independent = g.add(NodeKind::Number, [400., 0.]).unwrap();
    g.node_mut(independent)
        .unwrap()
        .params
        .insert("value".into(), 123.);
    g
}

#[test]
fn late_publication_and_coalesced_request_use_real_mailboxes() {
    let (tx, requests) = latest_channel::channel::<(u64, Graph)>();
    let (results, rx) = latest_channel::channel();
    let (ready, stage) = mpsc::channel();
    let (advance, gate) = mpsc::channel();
    let latest = Arc::new(AtomicU64::new(1));
    let revision = Arc::clone(&latest);
    tx.send((1, graph(1.)))
        .unwrap_or_else(|_| panic!("initial send"));
    let worker = std::thread::spawn(move || {
        let mut evaluator = Evaluator::default();
        evaluator.set_max_threads(4);
        let (id, g) = requests.recv().unwrap();
        let old = evaluator.evaluate(&g, &|| revision.load(Ordering::Relaxed) != id);
        assert!(!old.cancelled);
        assert_eq!(revision.load(Ordering::Relaxed), id);
        ready.send(()).unwrap();
        // Simulate preemption between the final revision check and send.
        gate.recv_timeout(WAIT).unwrap();
        results.send((id, old)).unwrap();
        ready.send(()).unwrap();
        gate.recv_timeout(WAIT).unwrap();
        let (id, g) = requests.try_recv().unwrap();
        assert_eq!(id, 3);
        let current = evaluator.evaluate(&g, &|| revision.load(Ordering::Relaxed) != id);
        assert!(!current.cancelled);
        assert_eq!(current.cached, 1);
        results.send((id, current)).unwrap();
        ready.send(()).unwrap();
        // No extra notification is required to wake a stopped worker.
        assert!(requests.recv().is_err());
    });

    stage.recv_timeout(WAIT).unwrap();
    latest.store(3, Ordering::Relaxed);
    tx.send((2, graph(2.))).unwrap_or_else(|_| panic!("send 2"));
    tx.send((3, graph(3.))).unwrap_or_else(|_| panic!("send 3"));
    advance.send(()).unwrap();
    stage.recv_timeout(WAIT).unwrap();
    let (old_revision, old) = rx.try_recv().unwrap();
    assert_ne!(old_revision, latest.load(Ordering::Relaxed));
    let mut serial = Evaluator::default();
    serial.set_max_threads(1);
    assert_eq!(old.outputs, serial.evaluate(&graph(1.), &|| false).outputs);
    advance.send(()).unwrap();
    stage.recv_timeout(WAIT).unwrap();
    let (id, result) = rx.try_recv().unwrap();
    assert_eq!(id, latest.load(Ordering::Relaxed));
    assert_eq!(
        result.outputs,
        serial.evaluate(&graph(3.), &|| false).outputs
    );
    drop(tx);
    worker.join().unwrap();
    assert!(matches!(
        rx.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
}

#[test]
fn one_shot_cancelled_parallel_cache_recovers_after_edit() {
    let before = graph(1.);
    let after = graph(7.);
    let mut serial = Evaluator::default();
    serial.set_max_threads(1);
    let expected = serial.evaluate(&after, &|| false);
    for threads in [1, 4] {
        for cutoff in [0, 8, 20] {
            let mut evaluator = Evaluator::default();
            evaluator.set_max_threads(threads);
            let first = evaluator.evaluate(&before, &|| false);
            assert!(!first.cancelled);
            let polls = AtomicUsize::new(0);
            let stopped =
                evaluator.evaluate(&after, &|| polls.fetch_add(1, Ordering::Relaxed) == cutoff);
            assert!(stopped.cancelled, "threads={threads}, cutoff={cutoff}");
            let resumed = evaluator.evaluate(&after, &|| false);
            assert!(!resumed.cancelled);
            assert_eq!(resumed.outputs, expected.outputs);
            let warm = evaluator.evaluate(&after, &|| false);
            assert_eq!(warm.outputs, expected.outputs);
            assert_eq!(warm.computed, 0);
            assert_eq!(warm.cached, after.nodes.len());
        }
    }
}

#[test]
fn duplicate_port_demands_and_cancelled_revision_keep_axes_independent() {
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    for (axis, value) in [("x", 2.), ("y", 7.), ("z", 11.)] {
        graph
            .node_mut(point)
            .unwrap()
            .params
            .insert(axis.into(), value);
    }
    let axes = [X_PORT, Y_PORT, Z_PORT].map(|port| PortRef { node: point, port });
    let sinks = [0., 100., 200., 300.].map(|y| {
        let id = graph.add(NodeKind::Add, [200., y]).unwrap();
        graph.node_mut(id).unwrap().params.insert("b".into(), 100.);
        id
    });
    let mut doc = PortProject::from_legacy(Project::new("revision ports", graph)).unwrap();
    for (axis, sink) in [axes[0], axes[0], axes[1], axes[2]].into_iter().zip(sinks) {
        doc.connect(axis, sink, "a").unwrap();
    }
    let requested = [axes[0], axes[1], axes[0], axes[2], axes[1]];
    let mut evaluator = PortEvaluator::default();
    let initial = evaluator
        .evaluate_safe(&doc, &requested, &|| false)
        .unwrap();
    let unique = PortEvaluator::default()
        .evaluate_safe(&doc, &axes, &|| false)
        .unwrap();
    assert_eq!(initial.outputs, unique.outputs);
    assert_eq!(initial.computed, unique.computed);
    doc.project
        .graph
        .node_mut(point)
        .unwrap()
        .params
        .insert("x".into(), 19.);
    let cancelled = evaluator.evaluate_safe(&doc, &requested, &|| true).unwrap();
    assert!(cancelled.cancelled);
    let resumed = evaluator
        .evaluate_safe(&doc, &requested, &|| false)
        .unwrap();
    let cold = PortEvaluator::default()
        .evaluate_safe(&doc, &axes, &|| false)
        .unwrap();
    assert!(!resumed.cancelled);
    assert_eq!(resumed.outputs, cold.outputs);
    for (port, value) in axes.into_iter().zip([19., 7., 11.]) {
        assert_eq!(
            resumed.outputs[&port],
            Ok(Tree::single(Value::Number(value)))
        );
    }
    for (sink, value) in sinks.into_iter().zip([119., 119., 107., 111.]) {
        assert_eq!(
            resumed.outputs[&PortRef::primary(sink)],
            Ok(Tree::single(Value::Number(value)))
        );
    }
}
