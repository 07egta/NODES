//! Same public evaluator fixture can be copied onto the baseline SHA.
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, NodeKind};
use std::sync::Barrier;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn mesh(count: usize) -> Graph {
    let mut graph = Graph::default();
    for i in 0..count {
        let id = graph.add(NodeKind::Sphere, [0., i as f32]).unwrap();
        let node = graph.node_mut(id).unwrap();
        node.params
            .insert("segments".into(), [16., 24., 48., 64.][i % 4]);
        node.params
            .insert("rings".into(), [8., 12., 24., 32.][i % 4]);
    }
    graph
}

fn scalar(count: usize, linked: bool) -> Graph {
    let mut graph = Graph::default();
    let mut previous = None;
    for i in 0..count {
        let kind = if linked && i > 0 {
            NodeKind::Add
        } else {
            NodeKind::Number
        };
        let id = graph.add(kind, [0., i as f32]).unwrap();
        if let Some(source) = previous {
            graph.connect(source, id, "a").unwrap();
        }
        previous = linked.then_some(id);
    }
    graph
}

fn evaluate(graph: &Graph, cap: usize) -> Evaluation {
    let mut evaluator = Evaluator::default();
    evaluator.set_max_threads(cap);
    evaluator.evaluate(graph, &|| false)
}

#[test]
fn concurrent_caps_errors_and_cancel_recovery_match_serial() {
    let mut graph = mesh(12);
    for _ in 0..2 {
        let id = graph.add(NodeKind::Divide, [0., 0.]).unwrap();
        graph.node_mut(id).unwrap().params.insert("b".into(), 0.);
    }
    let expected = evaluate(&graph, 1);
    assert!(!expected.cancelled);
    assert_eq!(expected.outputs.values().filter(|r| r.is_err()).count(), 2);
    for cap in [1, 2, 4, 8] {
        let gate = Barrier::new(2);
        std::thread::scope(|scope| {
            let run = || {
                gate.wait();
                let mut evaluator = Evaluator::default();
                evaluator.set_max_threads(cap);
                let calls = AtomicUsize::new(0);
                let stopped = evaluator.evaluate(&graph, &|| {
                    calls.fetch_add(1, Ordering::Relaxed) >= 15
                });
                assert!(stopped.cancelled);
                let actual = evaluator.evaluate(&graph, &|| false);
                assert!(!actual.cancelled);
                assert_eq!(actual.outputs, expected.outputs);
                let warm = evaluator.evaluate(&graph, &|| false);
                assert_eq!(warm.outputs, expected.outputs);
                assert_eq!(warm.cached, graph.nodes.len());
            };
            let left = scope.spawn(run);
            let right = scope.spawn(run);
            left.join().unwrap();
            right.join().unwrap();
        });
    }
}

fn percentile(samples: &[f64], percent: usize) -> f64 {
    assert!(!samples.is_empty());
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[(sorted.len() * percent).div_ceil(100) - 1]
}

// A separate sleeping thread is a CPU scheduling proxy, NOT a GUI event loop.
// Channel disconnect terminates it even if evaluation unwinds.
fn with_wake_probe(evaluate: impl FnOnce() -> Evaluation) -> (Evaluation, Vec<f64>) {
    let ready = Barrier::new(2);
    std::thread::scope(|scope| {
        let (sender, receiver) = mpsc::channel::<()>();
        let gate = &ready;
        let probe = scope.spawn(move || {
            let period = Duration::from_millis(2);
            let mut samples = Vec::new();
            gate.wait();
            loop {
                let start = Instant::now();
                if receiver.recv_timeout(period) != Err(mpsc::RecvTimeoutError::Timeout) {
                    break;
                }
                samples.push(start.elapsed().saturating_sub(period).as_secs_f64() * 1000.);
            }
            samples
        });
        ready.wait();
        let result = evaluate();
        drop(sender);
        (result, probe.join().unwrap())
    })
}

#[test]
#[ignore = "release evidence; not a timing gate"]
fn scheduler_release_matrix() {
    let logical = std::thread::available_parallelism().map_or(1, |n| n.get());
    println!(
        "scheduler_environment logical={logical} samples=11 profile_release={}",
        !cfg!(debug_assertions)
    );
    for (label, graph) in [
        ("chain", scalar(256, true)),
        ("scalar-wide", scalar(128, false)),
        ("mesh-narrow", mesh(2)),
        ("mesh-skew", mesh(48)),
    ] {
        let expected = evaluate(&graph, 1);
        assert!(expected.outputs.values().all(Result::is_ok));
        for cap in 1..=8 {
            // Fresh calling thread for each cap and workload; the first sample
            // includes pool creation if selected. Later cold graphs reuse TLS.
            std::thread::scope(|scope| {
                scope
                    .spawn(|| {
                        let mut cold = Vec::new();
                        let mut warm = Vec::new();
                        let mut wake = Vec::new();
                        for _ in 0..11 {
                            let mut evaluator = Evaluator::default();
                            evaluator.set_max_threads(cap);
                            let (actual, mut samples) =
                                with_wake_probe(|| evaluator.evaluate(&graph, &|| false));
                            assert!(!actual.cancelled);
                            assert_eq!(actual.computed, graph.nodes.len());
                            assert_eq!(actual.outputs, expected.outputs);
                            cold.push(actual.elapsed_ms);
                            wake.append(&mut samples);
                            let cached = evaluator.evaluate(&graph, &|| false);
                            assert!(!cached.cancelled);
                            assert_eq!(cached.cached, graph.nodes.len());
                            assert_eq!(cached.outputs, expected.outputs);
                            warm.push(cached.elapsed_ms);
                        }
                        let wake_p95 = if wake.is_empty() {
                            "NA".to_owned()
                        } else {
                            format!("{:.6}", percentile(&wake, 95))
                        };
                        println!(
                            "scheduler1357 workload={label} requested_cap={cap} nodes={} first_ms={:.6} cold_p50_ms={:.6} cold_p95_ms={:.6} warm_p50_ms={:.6} warm_p95_ms={:.6} wake_samples={} wake_p95_ms={wake_p95} parity=exact",
                            graph.nodes.len(),
                            cold[0],
                            percentile(&cold, 50),
                            percentile(&cold, 95),
                            percentile(&warm, 50),
                            percentile(&warm, 95),
                            wake.len()
                        );
                    })
                    .join()
                    .unwrap();
            });
        }
    }
}
