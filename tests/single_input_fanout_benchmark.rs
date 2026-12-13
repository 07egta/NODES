//! Single-input edit locality benchmark for the existing legacy Evaluator.
//! No production instrumentation: use public counters, timings and outputs.
//! Reproduce: cargo test --locked --release --test single_input_fanout_benchmark -- --ignored --nocapture --test-threads=1
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, NodeId, NodeKind};
use std::ops::Range;

fn fixture(total: usize, items: usize) -> (Graph, Vec<Range<usize>>) {
    let mut graph = Graph::default();
    graph.add(NodeKind::Series, [0., 0.]).unwrap();
    graph.add(NodeKind::Add, [0., 0.]).unwrap();
    let mut source = graph.nodes[0].clone();
    source.params.insert("step".into(), 2.);
    source.params.insert("count".into(), items as f64);
    let mut child = graph.nodes[1].clone();
    child.params.insert("b".into(), 3.);
    graph.nodes.clear();

    // Same topology and total work across edit locations; only the size of the
    // fanout reached by the changed input differs. Every group is independent.
    let widths = [1, total / 10, total / 2, total - 1 - total / 10 - total / 2];
    let mut groups = Vec::new();
    for (group, width) in widths.into_iter().enumerate() {
        let root = graph.nodes.len();
        let mut node = source.clone();
        node.id = root as NodeId;
        node.params.insert("start".into(), 10. * (group + 1) as f64);
        graph.nodes.push(node);
        for i in root + 1..root + width {
            let mut node = child.clone();
            node.id = i as NodeId;
            node.inputs.insert("a".into(), root as NodeId);
            graph.nodes.push(node);
        }
        groups.push(root..root + width);
    }
    graph.next_id = total as NodeId;
    assert_eq!(graph.nodes.len(), total);
    graph.validate().unwrap();
    (graph, groups)
}

fn evaluator(threads: usize) -> Evaluator {
    let mut result = Evaluator::default();
    result.set_max_threads(threads);
    result
}

fn verify(
    result: &Evaluation,
    groups: &[Range<usize>],
    items: usize,
    edited: usize,
    start: f64,
    dirty: Option<&Range<usize>>,
) {
    let total = groups.last().unwrap().end;
    let expected_computed = dirty.map_or(total, |range| range.len());
    assert!(!result.cancelled);
    assert_eq!(result.computed, expected_computed);
    assert_eq!(result.cached, total - expected_computed);
    assert_eq!(result.outputs.len(), total);
    assert_eq!(result.node_timings.len(), total);
    assert!(result.elapsed_ms.is_finite() && result.elapsed_ms >= 0.);
    for (group, range) in groups.iter().enumerate() {
        let base = if group == edited {
            start
        } else {
            10. * (group + 1) as f64
        };
        for i in range.clone() {
            let id = i as NodeId;
            let tree = result.outputs[&id].as_ref().unwrap();
            assert_eq!(tree.branches.len(), 1, "node {id}");
            let branch = &tree.branches[&vec![0]];
            assert_eq!(branch.len(), items, "node {id}");
            let offset = if i == range.start { 0. } else { 3. };
            for (j, value) in branch.iter().enumerate() {
                // Independent arithmetic oracle, not just agreement between caches.
                let expected = base + 2. * j as f64 + offset;
                assert_eq!(
                    value.number().unwrap().to_bits(),
                    expected.to_bits(),
                    "node {id} item {j}"
                );
            }
            let timing = &result.node_timings[&id];
            assert_eq!(
                timing.cached,
                dirty.is_some_and(|r| !r.contains(&i)),
                "node {id}"
            );
            assert!(timing.elapsed_ms.is_finite() && timing.elapsed_ms >= 0.);
        }
    }
}

fn median(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(f64::total_cmp);
    let middle = samples.len() / 2;
    if samples.len().is_multiple_of(2) {
        (samples[middle - 1] + samples[middle]) / 2.
    } else {
        samples[middle]
    }
}

fn exercise(total: usize, items: usize, threads: usize, pairs: usize) {
    for edited in 0..4 {
        let (mut graph, groups) = fixture(total, items);
        let dirty = &groups[edited];
        let root = dirty.start as NodeId;
        let original = 10. * (edited + 1) as f64;
        let mut incremental = evaluator(threads);
        let cold = incremental.evaluate(&graph, &|| false);
        verify(&cold, &groups, items, edited, original, None);
        let warm = incremental.evaluate(&graph, &|| false);
        verify(&warm, &groups, items, edited, original, Some(&(0..0)));
        assert_eq!(warm.outputs, cold.outputs);
        drop(cold);
        drop(warm);

        let mut delta_ms = Vec::with_capacity(pairs);
        let mut full_ms = Vec::with_capacity(pairs);
        // One discarded pair after priming, then balanced alternating execution
        // order. Input alternates so every measured sample changes exactly one
        // parameter. No fixture setup, mutation, assertions or printing is timed.
        for trial in 0..=pairs {
            let start = original + if trial % 2 == 0 { 1. } else { 2. };
            graph
                .node_mut(root)
                .unwrap()
                .params
                .insert("start".into(), start);
            let mut fresh = evaluator(threads);
            let delta_first = trial % 2 == 0;
            let (delta, full) = if delta_first {
                let delta = incremental.evaluate(&graph, &|| false);
                let full = fresh.evaluate(&graph, &|| false);
                (delta, full)
            } else {
                let full = fresh.evaluate(&graph, &|| false);
                let delta = incremental.evaluate(&graph, &|| false);
                (delta, full)
            };
            verify(&delta, &groups, items, edited, start, Some(dirty));
            verify(&full, &groups, items, edited, start, None);
            assert_eq!(delta.outputs, full.outputs);
            if trial == 0 {
                continue;
            }
            delta_ms.push(delta.elapsed_ms);
            full_ms.push(full.elapsed_ms);
            println!(
                "sample nodes={total} items={items} thread_cap={threads} root={root} trial={trial} order={} delta_computed={} delta_cached={} full_computed={} full_cached={} delta_ms={:.6} full_ms={:.6}",
                if delta_first {
                    "delta-first"
                } else {
                    "full-first"
                },
                delta.computed,
                delta.cached,
                full.computed,
                full.cached,
                delta.elapsed_ms,
                full.elapsed_ms
            );
        }
        println!(
            "summary nodes={total} items={items} thread_cap={threads} root={root} affected={} pairs={pairs} delta_p50_ms={:.6} full_p50_ms={:.6}",
            dirty.len(),
            median(delta_ms),
            median(full_ms)
        );
    }
}

#[test]
fn single_input_locality_smoke() {
    exercise(100, 8, 1, 2);
}

#[test]
#[ignore = "explicit release benchmark; timing is observational, not a pass/fail threshold"]
fn single_input_locality_measurement() {
    println!(
        "environment os={} arch={} logical_threads={} debug_assertions={}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::thread::available_parallelism().map_or(1, |n| n.get()),
        cfg!(debug_assertions)
    );
    for total in [100, 1_000] {
        for items in [1, 64] {
            for threads in [1, 4] {
                exercise(total, items, threads, 8);
            }
        }
    }
}
