//! Opt-in evaluator measurement; no product-side instrumentation in this checkout.
//! Run: cargo run --release --locked --example evaluator_measurement -- --full
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, NodeId, NodeKind};
use serde_json::{Value, json};
use std::time::Instant;

#[derive(Clone, Copy)]
enum Shape {
    Chain,
    Trees,
}

impl Shape {
    fn label(self) -> &'static str {
        match self {
            Self::Chain => "chain",
            Self::Trees => "tree_groups",
        }
    }
}

fn fixture(shape: Shape, count: usize) -> Graph {
    let kinds = match shape {
        Shape::Chain => vec![NodeKind::Number, NodeKind::Add],
        Shape::Trees => vec![
            NodeKind::Series,
            NodeKind::Graft,
            NodeKind::Flatten,
            NodeKind::Reroute,
            NodeKind::Add,
        ],
    };
    let mut graph = Graph::default();
    for kind in kinds {
        graph.add(kind, [0., 0.]).unwrap();
    }
    let templates = std::mem::take(&mut graph.nodes);
    for i in 0..count {
        let index = match shape {
            Shape::Chain => usize::from(i != 0),
            Shape::Trees => i % 5,
        };
        let mut node = templates[index].clone();
        node.id = i as NodeId;
        match (shape, index) {
            (Shape::Chain, 0) => {
                node.params.insert("value".into(), 2.);
            }
            (Shape::Trees, 0) => {
                node.params.insert("start".into(), 0.);
                node.params.insert("step".into(), 1.);
                node.params.insert("count".into(), 8.);
            }
            (_, _) => {
                let port = match node.kind {
                    NodeKind::Graft | NodeKind::Flatten => "geometry",
                    NodeKind::Reroute => "value",
                    NodeKind::Add => {
                        node.params.insert("b".into(), 1.);
                        "a"
                    }
                    _ => unreachable!(),
                };
                node.inputs.insert(port.into(), (i - 1) as NodeId);
            }
        }
        graph.nodes.push(node);
    }
    graph.next_id = count as NodeId;
    graph.validate().unwrap();
    graph
}

fn verify(graph: &Graph, shape: Shape, result: &Evaluation, phase: &str) {
    let count = graph.nodes.len();
    assert!(!result.cancelled);
    assert_eq!(result.outputs.len(), count);
    assert_eq!(result.node_timings.len(), count);
    let expected_counts = match phase {
        "cold" => (count, 0),
        "warm" => (0, count),
        "dirty_tail" => (1, count - 1),
        _ => unreachable!(),
    };
    assert_eq!((result.computed, result.cached), expected_counts);
    for node in &graph.nodes {
        let id = node.id as usize;
        let output = result.outputs[&node.id].as_ref().unwrap();
        let dirty = usize::from(phase == "dirty_tail" && id == count - 1);
        let expected: Vec<f64> = match shape {
            Shape::Chain => vec![(id + 2 + dirty) as f64],
            Shape::Trees => (0..8)
                .map(|v| (v + usize::from(id % 5 == 4) + dirty) as f64)
                .collect(),
        };
        let actual: Vec<f64> = output
            .branches
            .values()
            .flatten()
            .map(|v| v.number().unwrap())
            .collect();
        assert_eq!(actual, expected, "node {}", node.id);
        let branches = usize::from(matches!(shape, Shape::Trees) && id % 5 == 1);
        assert_eq!(output.branches.len(), if branches == 1 { 8 } else { 1 });
        let timing = result.node_timings[&node.id];
        assert!(timing.elapsed_ms.is_finite() && timing.elapsed_ms >= 0.);
        assert_eq!(
            timing.cached,
            phase == "warm" || (phase == "dirty_tail" && id != count - 1)
        );
    }
}

fn sample(
    evaluator: &mut Evaluator,
    graph: &Graph,
    shape: Shape,
    threads: usize,
    repeat: usize,
    phase: &str,
    emit: bool,
) {
    // The external probe inserts its reset here in a disposable worktree.
    let start = Instant::now();
    let result = evaluator.evaluate(graph, &|| false);
    let wall_ms = start.elapsed().as_secs_f64() * 1_000.;
    let phases = Value::Null;
    verify(graph, shape, &result, phase);
    if !emit {
        return;
    }
    let nodes: Vec<_> = graph
        .nodes
        .iter()
        .map(|node| {
            let t = result.node_timings[&node.id];
            let tree = result.outputs[&node.id].as_ref().unwrap();
            json!({
                "id": node.id, "kind": format!("{:?}", node.kind),
                "ms": t.elapsed_ms, "cached": t.cached,
                "branches": tree.branches.len(), "items": tree.item_count()
            })
        })
        .collect();
    println!(
        "{}",
        json!({
            "type": "sample", "shape": shape.label(), "count": graph.nodes.len(),
            "threads": threads, "repeat": repeat, "phase": phase,
            "wall_ms": wall_ms, "engine_ms": result.elapsed_ms,
            "computed": result.computed, "cached": result.cached,
            "cache_hit_rate": result.cached as f64 / (result.computed + result.cached) as f64,
            "probes": phases, "nodes": nodes
        })
    );
}

fn main() {
    let arg = std::env::args().nth(1);
    let quick = match arg.as_deref() {
        Some("--quick") => true,
        Some("--full") | None => false,
        _ => panic!("use --quick or --full"),
    };
    let repeats = if quick { 1 } else { 3 };
    let sha = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .expect("git revision required");
    assert!(sha.status.success());
    println!(
        "{}",
        json!({
            "type": "metadata", "schema": 1,
            "sha": String::from_utf8(sha.stdout).unwrap().trim(),
            "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
            "logical_cpus": std::thread::available_parallelism().map_or(1, |n| n.get()),
            "debug_assertions": cfg!(debug_assertions), "repeats": repeats
        })
    );
    run_matrix(quick, true);
}

fn run_matrix(quick: bool, emit_samples: bool) {
    let sizes: &[usize] = if quick { &[100] } else { &[100, 1_000, 10_000] };
    let repeats = if quick { 1 } else { 3 };
    for &count in sizes {
        for shape in [Shape::Chain, Shape::Trees] {
            for threads in [1, 4] {
                // One unreported warmup, followed by fresh evaluator per trial.
                for repeat in 0..=repeats {
                    let mut graph = fixture(shape, count);
                    let mut evaluator = Evaluator::default();
                    evaluator.set_max_threads(threads);
                    let emit = emit_samples && repeat > 0;
                    sample(&mut evaluator, &graph, shape, threads, repeat, "cold", emit);
                    sample(&mut evaluator, &graph, shape, threads, repeat, "warm", emit);
                    graph
                        .nodes
                        .last_mut()
                        .unwrap()
                        .params
                        .insert("b".into(), 2.);
                    sample(
                        &mut evaluator,
                        &graph,
                        shape,
                        threads,
                        repeat,
                        "dirty_tail",
                        emit,
                    );
                }
            }
        }
    }
}

#[test]
fn evaluator_measurement_quick_oracle() {
    run_matrix(true, false);
}
