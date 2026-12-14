//! A parameter change stops a heavy exact boolean inside the kernel, not only
//! between nodes, and the next evaluation still gives the uncancelled answer.
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind, Value};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Generous for loaded CI machines; the kernel usually stops within ~100 ms.
const STOPS_WITHIN: Duration = Duration::from_millis(2000);

/// Torus minus a cylinder that cuts through its tube: a single exact boolean
/// node that takes about 11 s in a dev build.
fn heavy_cut() -> (Graph, NodeId) {
    let mut graph = Graph::default();
    let torus = graph.add(NodeKind::ExactTorus, [0., 0.]).unwrap();
    let params = &mut graph.node_mut(torus).unwrap().params;
    params.insert("major".into(), 100.);
    params.insert("minor".into(), 30.);
    let cylinder = graph.add(NodeKind::ExactCylinder, [0., 100.]).unwrap();
    let params = &mut graph.node_mut(cylinder).unwrap().params;
    params.insert("radius".into(), 40.);
    params.insert("height".into(), 100.);
    let moved = graph.add(NodeKind::ExactMove, [200., 100.]).unwrap();
    let params = &mut graph.node_mut(moved).unwrap().params;
    params.insert("x".into(), 80.);
    params.insert("y".into(), 10.);
    params.insert("z".into(), -50.);
    graph.connect(cylinder, moved, "brep").unwrap();
    let cut = graph.add(NodeKind::ExactDifference, [400., 0.]).unwrap();
    graph.connect(torus, cut, "brep").unwrap();
    graph.connect(moved, cut, "other").unwrap();
    let volume = graph.add(NodeKind::ExactVolume, [600., 0.]).unwrap();
    graph.connect(cut, volume, "brep").unwrap();
    (graph, volume)
}

fn volume(evaluator: &mut Evaluator, graph: &Graph, id: NodeId) -> f64 {
    let evaluated = evaluator.evaluate(graph, &|| false);
    assert!(!evaluated.cancelled);
    let output = evaluated.outputs[&id].as_ref().unwrap();
    let values: Vec<_> = output.branches.values().flatten().collect();
    let [Value::Number(v)] = values[..] else {
        panic!("expected one volume, got {values:?}");
    };
    *v
}

#[test]
fn heavy_boolean_node_stops_soon_after_cancel_and_recovers() {
    let (graph, id) = heavy_cut();
    let started = Instant::now();
    let expected = volume(&mut Evaluator::default(), &graph, id);
    let full = started.elapsed();
    println!("uncancelled evaluation: {full:?}, volume {expected}");
    assert!(expected > 0.);

    let mut evaluator = Evaluator::default();
    for after in [Duration::ZERO, Duration::from_millis(150), full / 2] {
        let stop = Arc::new(AtomicBool::new(false));
        let raised = std::thread::scope(|scope| {
            let setter = scope.spawn(|| {
                std::thread::sleep(after);
                stop.store(true, Ordering::Relaxed);
                Instant::now()
            });
            let check = stop.clone();
            let evaluated = solidcraft_kernel::watch::cancellable(
                Arc::new(move || check.load(Ordering::Relaxed)),
                || evaluator.evaluate(&graph, &|| stop.load(Ordering::Relaxed)),
            );
            let done = Instant::now();
            let raised = setter.join().unwrap();
            assert!(
                evaluated.cancelled,
                "cancel after {after:?} was not reported"
            );
            done.saturating_duration_since(raised)
        });
        println!("cancel after {after:?}: evaluation returned {raised:?} later");
        assert!(
            raised < STOPS_WITHIN,
            "cancel after {after:?} took {raised:?}"
        );
        assert!(!solidcraft_kernel::watch::is_cancelled());
    }
    // Nothing from the cancelled runs is cached: the same evaluator recomputes
    // the bit-identical result.
    assert_eq!(
        volume(&mut evaluator, &graph, id).to_bits(),
        expected.to_bits()
    );
}
