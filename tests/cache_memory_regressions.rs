//! Result cache budgets must affect retention, not graph semantics or saved data.
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind, Value};
use std::hint::black_box;
use std::sync::Arc;
use std::time::Instant;

fn mesh_graph(count: usize) -> Graph {
    let mut graph = Graph::default();
    for index in 0..count {
        let id = graph.add(NodeKind::Sphere, [0., 0.]).unwrap();
        let node = graph.node_mut(id).unwrap();
        node.params.insert("segments".into(), 48.);
        node.params.insert("rings".into(), 24.);
        node.params.insert("radius".into(), 10. + index as f64);
    }
    graph
}

#[test]
fn warm_mesh_shares_payload_and_clear_releases_the_last_cache_reference() {
    let graph = mesh_graph(1);
    let id = graph.nodes[0].id;
    let mut evaluator = Evaluator::default();
    let cold = evaluator.evaluate(&graph, &|| false);
    let warm = evaluator.evaluate(&graph, &|| false);
    assert_eq!((cold.computed, warm.cached), (1, 1));
    let mesh = |evaluation: &nodes::engine::Evaluation| {
        let tree = evaluation.outputs[&id].as_ref().unwrap();
        let Some(Value::Mesh(mesh)) = tree.branches.values().flatten().next() else {
            panic!("sphere must produce a mesh");
        };
        Arc::clone(mesh)
    };
    let first = mesh(&cold);
    let second = mesh(&warm);
    assert!(Arc::ptr_eq(&first, &second));
    let weak = Arc::downgrade(&first);
    drop(first);
    drop(second);
    drop(cold);
    drop(warm);
    assert!(weak.upgrade().is_some());
    evaluator.clear_cache();
    assert!(weak.upgrade().is_none());
    assert_eq!(evaluator.cache_stats().entries, 0);
    assert_eq!(evaluator.cache_stats().estimated_bytes, 0);
    assert_eq!(evaluator.evaluate(&graph, &|| false).computed, 1);
}

#[test]
fn constrained_cache_and_disabled_cache_match_cold_evaluations() {
    let mut graph = mesh_graph(12);
    let mut evaluator = Evaluator::default();
    let initial = evaluator.evaluate(&graph, &|| false);
    assert!(initial.outputs.values().all(Result::is_ok));
    let full_bytes = evaluator.cache_stats().estimated_bytes;
    assert_eq!(evaluator.cache_stats().entries, 12);
    evaluator.set_cache_budget_bytes(full_bytes / 3);
    assert!(evaluator.cache_stats().entries < 12);
    assert!(evaluator.cache_stats().evictions > 0);
    assert!(evaluator.cache_stats().estimated_bytes <= full_bytes / 3);

    for iteration in 0..8 {
        let id = graph.nodes[iteration % 12].id;
        graph
            .node_mut(id)
            .unwrap()
            .params
            .insert("radius".into(), 30. + iteration as f64);
        let actual = evaluator.evaluate(&graph, &|| false);
        let expected = Evaluator::default().evaluate(&graph, &|| false);
        assert!(!actual.cancelled);
        assert!(actual.outputs.values().all(Result::is_ok));
        assert_eq!(actual.outputs, expected.outputs);
        assert!(evaluator.cache_stats().estimated_bytes <= full_bytes / 3);
    }

    evaluator.set_cache_budget_bytes(0);
    for _ in 0..2 {
        let uncached = evaluator.evaluate(&graph, &|| false);
        assert_eq!((uncached.computed, uncached.cached), (12, 0));
        assert_eq!(
            uncached.outputs,
            Evaluator::default().evaluate(&graph, &|| false).outputs
        );
        assert_eq!(evaluator.cache_stats().entries, 0);
        assert_eq!(evaluator.cache_stats().estimated_bytes, 0);
    }

    // An explicit release cannot invalidate an evaluation returned to the caller.
    let mut evaluator = Evaluator::default();
    let output = evaluator.evaluate(&graph, &|| false);
    evaluator.clear_cache();
    assert_eq!(
        output.outputs,
        Evaluator::default().evaluate(&graph, &|| false).outputs
    );
}

#[test]
fn repeated_edits_deletions_and_cancels_keep_retention_bounded() {
    let mut graph = Graph::default();
    for _ in 0..32 {
        graph.add(NodeKind::Number, [0., 0.]).unwrap();
    }
    let mut evaluator = Evaluator::default();
    evaluator.set_max_threads(1);
    evaluator.set_cache_budget_bytes(16 * 1024);

    for iteration in 0..512 {
        let index = iteration % graph.nodes.len();
        let id = graph.nodes[index].id;
        graph
            .node_mut(id)
            .unwrap()
            .params
            .insert("value".into(), iteration as f64);
        if iteration % 8 == 0 {
            // The evaluator requires a Sync callback even for a serial run.
            let polls = std::sync::atomic::AtomicUsize::new(0);
            let stopped = evaluator.evaluate(&graph, &|| {
                polls.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= 8
            });
            assert!(stopped.cancelled);
        }
        if iteration % 16 == 0 {
            graph.nodes.remove(index);
            graph.add(NodeKind::Number, [0., 0.]).unwrap();
        }
        let result = evaluator.evaluate(&graph, &|| false);
        assert!(!result.cancelled);
        assert_eq!(
            result.outputs,
            Evaluator::default().evaluate(&graph, &|| false).outputs
        );
        let stats = evaluator.cache_stats();
        assert!(stats.entries <= graph.nodes.len());
        assert!(stats.estimated_bytes <= stats.budget_bytes);
    }
    graph.nodes.clear();
    evaluator.evaluate(&graph, &|| false);
    assert_eq!(evaluator.cache_stats().entries, 0);
    assert_eq!(evaluator.cache_stats().estimated_bytes, 0);
}

/// Reproduce with cargo test --release --test cache_memory_regressions --
/// --ignored --nocapture. Use a fresh process per budget for external peak RSS.
#[test]
#[ignore = "manual release cache workload; use external RSS sampling"]
fn cache_budget_workload() {
    let budget = std::env::var("NODES_BENCH_CACHE_MIB")
        .ok()
        .map(|value| value.parse::<usize>().expect("integer MiB budget"))
        .unwrap_or(256)
        .checked_mul(1024 * 1024)
        .expect("cache budget fits usize");
    let mut graph = mesh_graph(48);
    let mut evaluator = Evaluator::default();
    evaluator.set_max_threads(1);
    evaluator.set_cache_budget_bytes(budget);
    let cold = evaluator.evaluate(&graph, &|| false);
    assert!(cold.outputs.values().all(Result::is_ok));
    println!(
        "cold_ms={:.3} entries={} estimated_bytes={}",
        cold.elapsed_ms,
        evaluator.cache_stats().entries,
        evaluator.cache_stats().estimated_bytes
    );
    drop(cold);

    let mut hits = 0usize;
    let mut misses = 0usize;
    let mut peak_estimated_bytes = 0usize;
    let mut timings = Vec::with_capacity(128);
    for iteration in 0..128 {
        let id: NodeId = graph.nodes[iteration % 48].id;
        if iteration % 4 == 0 {
            graph
                .node_mut(id)
                .unwrap()
                .params
                .insert("radius".into(), 100. + iteration as f64);
        }
        let start = Instant::now();
        let result = evaluator.evaluate(&graph, &|| false);
        timings.push(start.elapsed().as_secs_f64() * 1000.);
        assert!(!result.cancelled && result.outputs.values().all(Result::is_ok));
        hits += result.cached;
        misses += result.computed;
        let stats = evaluator.cache_stats();
        peak_estimated_bytes = peak_estimated_bytes.max(stats.estimated_bytes);
        assert!(stats.estimated_bytes <= budget);
        black_box(result);
    }
    timings.sort_by(f64::total_cmp);
    let stats = evaluator.cache_stats();
    println!(
        "budget_bytes={budget} hits={hits} misses={misses} hit_rate={:.6} median_ms={:.3} p95_ms={:.3} peak_observed_estimated_bytes={peak_estimated_bytes} evictions={} entries={}",
        hits as f64 / (hits + misses) as f64,
        (timings[63] + timings[64]) / 2.,
        timings[121],
        stats.evictions,
        stats.entries
    );
    let expected = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        evaluator.evaluate(&graph, &|| false).outputs,
        expected.outputs
    );
}
