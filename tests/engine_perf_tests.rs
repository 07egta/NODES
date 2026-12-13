//! Speed contracts for the evaluator: only downstream nodes are recomputed, cancelled or cached
//! runs give the same result as a fresh run, and generous time limits catch accidental
//! slow-downs. The limits are far above normal values so slow CI machines do not fail;
//! the measured times are printed (`cargo test --test engine_perf_tests -- --nocapture`).
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, NodeId, NodeKind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

const CHAIN: usize = 2_000;
/// Far above any normal value; only a real regression (e.g. quadratic time) reaches it.
const LIMIT_MS: f64 = 20_000.;

/// Reusable, baseline-compatible fan-out receipt. Counts only the unique live
/// vertex/index Vec capacities in the completed evaluation, not process RSS.
#[test]
fn mesh_merge_transfer_profile() {
    use nodes::model::{Mesh, Value};
    use std::collections::BTreeSet;
    use std::mem::size_of;
    use std::sync::Arc;

    fn mesh_of(ev: &Evaluation, id: NodeId) -> &Arc<Mesh> {
        match &ev.outputs[&id].as_ref().unwrap().branches[&vec![0]][0] {
            Value::Mesh(mesh) => mesh,
            _ => panic!("expected mesh"),
        }
    }

    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Plane, [0., 0.]).unwrap();
    graph
        .node_mut(source)
        .unwrap()
        .params
        .insert("divisions".into(), 128.);
    let mut merges = Vec::new();
    for _ in 0..12 {
        let id = graph.add(NodeKind::Merge, [200., 0.]).unwrap();
        graph.connect(source, id, "geometry").unwrap();
        merges.push(id);
    }

    for workers in [1, 8] {
        let mut times = Vec::new();
        let mut merge_times = Vec::new();
        let mut peak_retained_bytes = 0usize;
        let mut unique_count = 0usize;
        for _ in 0..7 {
            let mut evaluator = Evaluator::default();
            evaluator.set_max_threads(workers);
            let ev = evaluator.evaluate(&graph, &|| false);
            assert!(!ev.cancelled);
            assert_eq!(ev.computed, 13);
            let original = mesh_of(&ev, source);
            assert_eq!(original.vertices.len(), 16_641);
            assert_eq!(original.triangles.len(), 32_768);
            let mut seen = BTreeSet::new();
            let mut retained_bytes = 0;
            for id in std::iter::once(source).chain(merges.iter().copied()) {
                let mesh = mesh_of(&ev, id);
                assert_eq!(mesh.as_ref(), original.as_ref());
                if seen.insert(Arc::as_ptr(mesh)) {
                    retained_bytes += mesh.vertices.capacity() * size_of::<[f64; 3]>()
                        + mesh.triangles.capacity() * size_of::<[u32; 3]>();
                }
            }
            peak_retained_bytes = peak_retained_bytes.max(retained_bytes);
            unique_count = seen.len();
            times.push(ev.elapsed_ms);
            merge_times.push(
                merges
                    .iter()
                    .map(|id| ev.node_timings[id].elapsed_ms)
                    .sum::<f64>(),
            );
        }
        times.sort_by(f64::total_cmp);
        merge_times.sort_by(f64::total_cmp);
        println!(
            "mesh_merge_transfer workers={workers} samples=7 unique_meshes={unique_count} \
             peak_retained_geometry_bytes={peak_retained_bytes} median_eval_ms={:.3} \
             median_sum_merge_node_ms={:.3}",
            times[3], merge_times[3]
        );
    }
}

fn chain(count: usize) -> Graph {
    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph.add(NodeKind::Add, [200., 0.]).unwrap();
    let number = graph.nodes[0].clone();
    let mut add = graph.nodes[1].clone();
    add.params.insert("b".into(), 1.);
    graph.nodes = (0..count)
        .map(|index| {
            let mut node = if index == 0 {
                number.clone()
            } else {
                add.clone()
            };
            node.id = index as NodeId;
            if index > 0 {
                node.inputs.insert("a".into(), (index - 1) as NodeId);
            }
            node
        })
        .collect();
    graph.next_id = count as NodeId;
    graph.validate().unwrap();
    graph
}

/// Many independent meshes: one graph level wide enough to use the worker threads.
fn wide(count: usize) -> Graph {
    let mut graph = Graph::default();
    for i in 0..count {
        let sphere = graph.add(NodeKind::Sphere, [0., i as f32 * 80.]).unwrap();
        let node = graph.node_mut(sphere).unwrap();
        node.params.insert("segments".into(), (24 + i % 8) as f64);
        node.params.insert("rings".into(), (12 + i % 4) as f64);
    }
    graph
}

fn assert_same(a: &Evaluation, b: &Evaluation) {
    assert_eq!(a.outputs, b.outputs);
}

#[test]
fn edit_recomputes_only_downstream_and_results_match_a_fresh_run() {
    let mut graph = chain(CHAIN);
    let mut evaluator = Evaluator::default();
    let start = Instant::now();
    let cold = evaluator.evaluate(&graph, &|| false);
    let cold_ms = start.elapsed().as_secs_f64() * 1000.;
    assert_eq!((cold.computed, cold.cached), (CHAIN, 0));

    let start = Instant::now();
    let warm = evaluator.evaluate(&graph, &|| false);
    let warm_ms = start.elapsed().as_secs_f64() * 1000.;
    assert_eq!((warm.computed, warm.cached), (0, CHAIN));
    assert_same(&cold, &warm);

    // A change at the very end touches one node; a change at the start touches all of them.
    let last = (CHAIN - 1) as NodeId;
    graph.node_mut(last).unwrap().params.insert("b".into(), 5.);
    let start = Instant::now();
    let tail = evaluator.evaluate(&graph, &|| false);
    let tail_ms = start.elapsed().as_secs_f64() * 1000.;
    assert_eq!((tail.computed, tail.cached), (1, CHAIN - 1));
    assert_same(&tail, &Evaluator::default().evaluate(&graph, &|| false));

    graph.node_mut(0).unwrap().params.insert("value".into(), 3.);
    let start = Instant::now();
    let head = evaluator.evaluate(&graph, &|| false);
    let head_ms = start.elapsed().as_secs_f64() * 1000.;
    assert_eq!(head.computed, CHAIN);
    assert_same(&head, &Evaluator::default().evaluate(&graph, &|| false));

    println!(
        "chain={CHAIN} cold_ms={cold_ms:.3} warm_ms={warm_ms:.3} edit_last_ms={tail_ms:.3} edit_first_ms={head_ms:.3}"
    );
    for ms in [cold_ms, warm_ms, tail_ms, head_ms] {
        assert!(ms < LIMIT_MS, "{ms} ms");
    }
}

#[test]
fn cancelled_run_stops_early_keeps_no_partial_result_and_next_run_is_correct() {
    let graph = chain(CHAIN);
    let mut evaluator = Evaluator::default();
    let polls = AtomicUsize::new(0);
    let start = Instant::now();
    let stopped = evaluator.evaluate(&graph, &|| polls.fetch_add(1, Ordering::Relaxed) >= 50);
    let stop_ms = start.elapsed().as_secs_f64() * 1000.;
    assert!(stopped.cancelled);
    assert!(stopped.computed < CHAIN);
    // Nothing from the interrupted run may leak into the next one.
    let again = evaluator.evaluate(&graph, &|| false);
    assert!(!again.cancelled);
    assert_eq!(again.computed + again.cached, CHAIN);
    assert_same(&again, &Evaluator::default().evaluate(&graph, &|| false));
    println!(
        "cancel after 50 polls: computed={} stop_ms={stop_ms:.3}",
        stopped.computed
    );
    assert!(stop_ms < LIMIT_MS);
}

#[test]
fn parallel_and_sequential_levels_give_identical_results() {
    let graph = wide(48);
    let mut sequential = Evaluator::default();
    sequential.set_max_threads(1);
    let start = Instant::now();
    let one = sequential.evaluate(&graph, &|| false);
    let one_ms = start.elapsed().as_secs_f64() * 1000.;
    let mut parallel = Evaluator::default();
    parallel.set_max_threads(8);
    let start = Instant::now();
    let many = parallel.evaluate(&graph, &|| false);
    let many_ms = start.elapsed().as_secs_f64() * 1000.;
    assert_eq!((one.computed, many.computed), (48, 48));
    assert!(one.outputs.values().all(Result::is_ok));
    assert_same(&one, &many);
    println!("wide=48 one_thread_ms={one_ms:.3} eight_threads_ms={many_ms:.3}");
    assert!(one_ms < LIMIT_MS && many_ms < LIMIT_MS);
}

/// A changed source can be absorbed by a node without changing its output.
/// Measure cold, warm, cutoff and local edit costs at each requested scale.
#[test]
fn unchanged_output_stops_recomputation_at_three_scales() {
    for count in [100, 1_000, 10_000] {
        let mut graph = chain(count);
        graph.nodes[0].params.insert("value".into(), 2.);
        graph.nodes[1].kind = NodeKind::Multiply;
        graph.nodes[1].params.insert("b".into(), 0.);
        graph.validate().unwrap();
        let mut evaluator = Evaluator::default();

        let cold = evaluator.evaluate(&graph, &|| false);
        assert_eq!((cold.computed, cold.cached), (count, 0));
        assert!(cold.outputs.values().all(Result::is_ok));
        let warm = evaluator.evaluate(&graph, &|| false);
        assert_eq!((warm.computed, warm.cached), (0, count));
        assert_same(&cold, &warm);

        graph.nodes[0].params.insert("value".into(), 3.);
        let cutoff = evaluator.evaluate(&graph, &|| false);
        assert_eq!((cutoff.computed, cutoff.cached), (2, count - 2));
        assert_same(&cutoff, &Evaluator::default().evaluate(&graph, &|| false));
        assert!(!cutoff.node_timings[&0].cached);
        assert!(!cutoff.node_timings[&1].cached);
        assert!(cutoff.node_timings[&2].cached);

        graph.nodes[count - 1].params.insert("b".into(), 2.);
        let tail = evaluator.evaluate(&graph, &|| false);
        assert_eq!((tail.computed, tail.cached), (1, count - 1));
        assert_same(&tail, &Evaluator::default().evaluate(&graph, &|| false));

        println!(
            "flow nodes={count} cold_ms={:.3} warm_ms={:.3} cutoff_ms={:.3} tail_ms={:.3}",
            cold.elapsed_ms, warm.elapsed_ms, cutoff.elapsed_ms, tail.elapsed_ms
        );
        for run in [&cold, &warm, &cutoff, &tail] {
            assert!(!run.cancelled);
            assert!(run.elapsed_ms < LIMIT_MS);
        }
    }
}

#[test]
fn signed_zero_change_must_not_be_pruned() {
    let mut graph = chain(3);
    graph.nodes[0].params.insert("value".into(), 2.);
    graph.nodes[1].kind = NodeKind::Multiply;
    graph.nodes[1].params.insert("b".into(), 0.);
    graph.nodes[2].kind = NodeKind::Multiply;
    graph.nodes[2].params.insert("b".into(), 1.);
    graph.validate().unwrap();

    let mut evaluator = Evaluator::default();
    let positive = evaluator.evaluate(&graph, &|| false);
    let number_bits = |evaluation: &Evaluation| {
        evaluation.outputs[&2].as_ref().unwrap().branches[&vec![0]][0]
            .number()
            .unwrap()
            .to_bits()
    };
    assert_eq!(number_bits(&positive), 0.0_f64.to_bits());
    graph.nodes[0].params.insert("value".into(), -2.);
    let negative = evaluator.evaluate(&graph, &|| false);
    assert_eq!((negative.computed, negative.cached), (3, 0));
    assert_eq!(number_bits(&negative), (-0.0_f64).to_bits());
    let fresh = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(number_bits(&negative), number_bits(&fresh));
}

#[test]
fn sparse_reordered_graph_preserves_wire_order_and_duplicate_dependencies() {
    let mut graph = chain(4);
    graph.nodes[2].inputs.insert("b".into(), 1);
    let baseline = graph.topological_order().unwrap();
    let expected = Evaluator::default().evaluate(&graph, &|| false);
    for node in &mut graph.nodes {
        node.id = node.id * 100 + 100;
        for source in node.inputs.values_mut() {
            *source = *source * 100 + 100;
        }
    }
    graph.next_id = 500;
    graph.nodes.reverse();
    assert_eq!(
        graph.topological_order().unwrap(),
        baseline.iter().map(|id| id * 100 + 100).collect::<Vec<_>>()
    );
    let actual = Evaluator::default().evaluate(&graph, &|| false);
    for (id, output) in &expected.outputs {
        assert_eq!(&actual.outputs[&(id * 100 + 100)], output);
    }
}

#[test]
fn graph_scale_limit_is_explicit() {
    let graph = chain(10_000);
    let mut oversized = graph.clone();
    let template = graph.nodes[0].clone();
    oversized.nodes = (0..100_000)
        .map(|id| {
            let mut node = template.clone();
            node.id = id;
            node
        })
        .collect();
    oversized.next_id = 100_000;
    assert!(oversized.topological_order().is_err());
}

#[test]
fn repeated_parallel_edits_and_cancellation_match_serial_reference() {
    let mut graph = wide(24);
    let mut evaluator = Evaluator::default();
    for threads in [1, 2, 4, 8] {
        evaluator.set_max_threads(threads);
        for iteration in 0..4 {
            for node in &mut graph.nodes {
                node.params
                    .insert("segments".into(), (16 + iteration) as f64);
            }
            let polls = AtomicUsize::new(0);
            let interrupted =
                evaluator.evaluate(&graph, &|| polls.fetch_add(1, Ordering::Relaxed) >= 64);
            assert!(interrupted.cancelled);
            let actual = evaluator.evaluate(&graph, &|| false);
            let mut reference = Evaluator::default();
            reference.set_max_threads(1);
            let expected = reference.evaluate(&graph, &|| false);
            assert!(!actual.cancelled);
            assert!(expected.outputs.values().all(Result::is_ok));
            assert_same(&actual, &expected);
            let warm = evaluator.evaluate(&graph, &|| false);
            assert_same(&warm, &expected);
            assert_eq!(warm.cached, graph.nodes.len());
        }
    }
}

// Exercise the same graph and exact output contract at each thread cap.
// Timings are informational; a busy or differently configured runner must
// not turn scheduler latency into a flaky correctness assertion.
#[test]
fn scheduler_thread_matrix() {
    let mut scalars = Graph::default();
    for i in 0..128 {
        scalars.add(NodeKind::Number, [0., i as f32]).unwrap();
    }
    let mut skewed = wide(48);
    for (i, node) in skewed.nodes.iter_mut().enumerate() {
        node.params
            .insert("segments".into(), [16., 24., 48., 64.][i % 4]);
        node.params
            .insert("rings".into(), [8., 12., 24., 32.][i % 4]);
    }
    for (label, graph) in [
        ("chain", chain(256)),
        ("scalar-wide", scalars),
        ("mesh-narrow", wide(2)),
        ("mesh-skew", skewed),
    ] {
        let mut reference = Evaluator::default();
        reference.set_max_threads(1);
        let expected = reference.evaluate(&graph, &|| false);
        assert!(expected.outputs.values().all(Result::is_ok));
        assert_eq!(expected.computed, graph.nodes.len());
        for threads in [1, 2, 4, 8] {
            let mut cold = [0.; 3];
            let mut warm = [0.; 3];
            for (cold_ms, warm_ms) in cold.iter_mut().zip(&mut warm) {
                let mut evaluator = Evaluator::default();
                evaluator.set_max_threads(threads);
                let run = evaluator.evaluate(&graph, &|| false);
                *cold_ms = run.elapsed_ms;
                assert!(!run.cancelled);
                assert_eq!(run.computed, graph.nodes.len());
                assert_same(&run, &expected);
                let cached = evaluator.evaluate(&graph, &|| false);
                *warm_ms = cached.elapsed_ms;
                assert!(!cached.cancelled);
                assert_eq!(cached.cached, graph.nodes.len());
                assert_same(&cached, &expected);
            }
            let first = cold[0];
            cold.sort_by(f64::total_cmp);
            warm.sort_by(f64::total_cmp);
            println!(
                "scheduler_matrix workload={label} cap={threads} first_ms={first:.3} cold_median_ms={:.3} warm_median_ms={:.3}",
                cold[1], warm[1]
            );
        }
    }
}
