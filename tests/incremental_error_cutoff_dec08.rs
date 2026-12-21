//! Independent legacy-evaluator error-boundary regression and paired timing fixture.
//! Tests assert counts and outputs, not hardware-dependent durations.
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, NodeId, NodeKind};
use std::sync::atomic::{AtomicUsize, Ordering};

const SCALES: [usize; 3] = [100, 1_000, 10_000];

fn graph(count: usize) -> Graph {
    let mut g = Graph::default();
    g.add(NodeKind::Number, [0., 0.]).unwrap();
    g.add(NodeKind::Divide, [0., 0.]).unwrap();
    g.add(NodeKind::Add, [0., 0.]).unwrap();
    let root = g.nodes[0].clone();
    let mut div = g.nodes[1].clone();
    div.params.insert("b".into(), 0.);
    let mut add = g.nodes[2].clone();
    add.params.insert("b".into(), 1.);
    let split = count / 2;
    g.nodes = (0..count)
        .map(|index| {
            let mut node = match index {
                0 => root.clone(),
                1 => div.clone(),
                i if i == split => root.clone(),
                _ => add.clone(),
            };
            node.id = index as NodeId;
            if index == 0 || index == split {
                node.params
                    .insert("value".into(), if index == 0 { 2. } else { 10. });
            } else {
                node.inputs.insert("a".into(), (index - 1) as NodeId);
            }
            node
        })
        .collect();
    g.next_id = count as NodeId;
    g.validate().unwrap();
    g
}

fn evaluator() -> Evaluator {
    let mut e = Evaluator::default();
    e.set_max_threads(1);
    e
}

fn number(result: &Evaluation, id: NodeId) -> f64 {
    let t = result.outputs[&id].as_ref().unwrap();
    assert_eq!(t.branches.len(), 1);
    let values = &t.branches[&vec![0]];
    assert_eq!(values.len(), 1);
    values[0].number().unwrap()
}

fn error(result: &Evaluation, id: NodeId) -> &str {
    result.outputs[&id].as_ref().unwrap_err()
}

fn check_results(g: &Graph, actual: &Evaluation, source: f64, divisor: f64) {
    let fresh = evaluator().evaluate(g, &|| false);
    assert!(!actual.cancelled && !fresh.cancelled);
    assert_eq!(actual.outputs, fresh.outputs);
    let split = g.nodes.len() / 2;
    assert_eq!(number(actual, 0).to_bits(), source.to_bits());
    assert_eq!(actual.outputs.len(), g.nodes.len());
    for i in 1..split {
        let id = i as NodeId;
        if divisor == 0. || divisor.abs() > 1e6 {
            assert!(!error(actual, id).is_empty());
            if i > 2 {
                assert_eq!(error(actual, id), error(actual, 2));
            }
        } else {
            assert_eq!(
                number(actual, id).to_bits(),
                (source / divisor + (i - 1) as f64).to_bits()
            );
        }
    }
    for i in split..g.nodes.len() {
        assert_eq!(
            number(actual, i as NodeId).to_bits(),
            (10. + (i - split) as f64).to_bits()
        );
    }
}

fn assert_computed(run: &Evaluation, n: usize, computed: std::ops::Range<usize>) {
    assert!(!run.cancelled);
    assert_eq!(run.computed, computed.len());
    assert_eq!(run.cached, n - computed.len());
    assert_eq!(run.node_timings.len(), n);
    for i in 0..n {
        assert_eq!(
            run.node_timings[&(i as NodeId)].cached,
            !computed.contains(&i),
            "node {i}"
        );
    }
}

#[test]
fn identical_error_stops_at_the_error_boundary_at_three_scales() {
    for n in SCALES {
        let mut g = graph(n);
        let mut e = evaluator();
        let cold = e.evaluate(&g, &|| false);
        assert_computed(&cold, n, 0..n);
        check_results(&g, &cold, 2., 0.);
        let warm = e.evaluate(&g, &|| false);
        assert_computed(&warm, n, 0..0);

        // Changing A changes Number but does not change the division error.
        g.nodes[0].params.insert("value".into(), 3.);
        let repeated = e.evaluate(&g, &|| false);
        assert_eq!(error(&cold, 1), error(&repeated, 1));
        assert_computed(&repeated, n, 0..2);
        check_results(&g, &repeated, 3., 0.);

        // A genuinely different error advances the Divide revision. Add still
        // sees exactly the same blocked-input error, so propagation ends there.
        g.nodes[1].params.insert("b".into(), 1_000_001.);
        let changed = e.evaluate(&g, &|| false);
        assert_ne!(error(&repeated, 1), error(&changed, 1));
        assert_eq!(error(&repeated, 2), error(&changed, 2));
        assert_computed(&changed, n, 1..3);
        check_results(&g, &changed, 3., 1_000_001.);

        // Error -> value and value -> error invalidate the whole affected chain.
        g.nodes[1].params.insert("b".into(), 2.);
        let repaired = e.evaluate(&g, &|| false);
        assert_computed(&repaired, n, 1..n / 2);
        check_results(&g, &repaired, 3., 2.);
        g.nodes[1].params.insert("b".into(), 0.);
        let broken = e.evaluate(&g, &|| false);
        assert_computed(&broken, n, 1..n / 2);
        check_results(&g, &broken, 3., 0.);

        println!(
            "nodes={n} cold={}/{} warm={}/{} same_error={}/{} changed_error={}/{} repair={}/{} rebreak={}/{} same_error_ms={:.3}",
            cold.computed,
            cold.cached,
            warm.computed,
            warm.cached,
            repeated.computed,
            repeated.cached,
            changed.computed,
            changed.cached,
            repaired.computed,
            repaired.cached,
            broken.computed,
            broken.cached,
            repeated.elapsed_ms,
        );
    }
}

#[test]
fn interrupted_error_edit_cannot_publish_stale_success_or_error() {
    let mut g = graph(100);
    let mut e = evaluator();
    e.evaluate(&g, &|| false);
    g.nodes[0].params.insert("value".into(), 7.);
    let polls = AtomicUsize::new(0);
    let partial = e.evaluate(&g, &|| polls.fetch_add(1, Ordering::Relaxed) >= 30);
    assert!(partial.cancelled);
    let resumed = e.evaluate(&g, &|| false);
    check_results(&g, &resumed, 7., 0.);
    g.nodes[1].params.insert("b".into(), 2.);
    let repaired = e.evaluate(&g, &|| false);
    check_results(&g, &repaired, 7., 2.);
    let warm = e.evaluate(&g, &|| false);
    assert_computed(&warm, 100, 0..0);
}

/// Copy this file unchanged into the pinned baseline and candidate checkouts.
/// Run only this ignored test to compare actual legacy/candidate counts and times.
/// Both implementations must pass the same independent output checks.
#[test]
#[ignore = "paired release timing; no wall-clock threshold"]
fn paired_repeated_error_edit_timing() {
    for n in SCALES {
        let mut g = graph(n);
        let mut e = evaluator();
        let cold = e.evaluate(&g, &|| false);
        check_results(&g, &cold, 2., 0.);
        let warm = e.evaluate(&g, &|| false);
        assert_computed(&warm, n, 0..0);
        let mut samples = Vec::new();
        for i in 0..9 {
            let input = 3. + i as f64;
            g.nodes[0].params.insert("value".into(), input);
            let result = e.evaluate(&g, &|| false);
            assert_eq!(result.computed + result.cached, n);
            assert!(result.computed == 2 || result.computed == n / 2);
            check_results(&g, &result, input, 0.);
            samples.push(result.elapsed_ms);
            println!(
                "nodes={n} trial={i} computed={} cached={} ms={:.6}",
                result.computed, result.cached, result.elapsed_ms
            );
        }
        samples.sort_by(f64::total_cmp);
        println!(
            "nodes={n} p50_ms={:.6} min_ms={:.6} max_ms={:.6}",
            samples[4], samples[0], samples[8]
        );
    }
}
