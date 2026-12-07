//! Differential evaluation regression for simultaneous edits and converging branches.
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, NodeId, NodeKind};

const WIDTH: usize = 10;

fn set_parameter(graph: &mut Graph, index: usize, key: &str, value: f64) {
    graph.nodes[index].params.insert(key.into(), value);
}

fn fixture(values: &[(f64, f64)]) -> Graph {
    let mut graph = Graph::default();
    for kind in [
        NodeKind::Number,
        NodeKind::Number,
        NodeKind::Add,
        NodeKind::Add,
        NodeKind::Add,
        NodeKind::Multiply,
        NodeKind::Add,
        NodeKind::Add,
        NodeKind::Subtract,
        NodeKind::Add,
    ] {
        graph.add(kind, [0., 0.]).unwrap();
    }
    for (id, value) in [(2, 2.), (3, 3.), (5, 2.), (6, 10.), (7, 1.), (9, 5.)] {
        set_parameter(&mut graph, id, "b", value);
    }
    for (from, to, input) in [
        (0, 2, "a"),
        (1, 3, "a"),
        (2, 4, "a"),
        (3, 4, "b"),
        (0, 5, "a"),
        (4, 6, "a"),
        (5, 7, "a"),
        (4, 8, "a"),
        (4, 8, "b"),
        (8, 9, "a"),
    ] {
        graph.connect(from, to, input).unwrap();
    }
    // Use validated templates to avoid repeated whole-graph connection validation
    // during fixture construction. This setup is excluded from all timings.
    let prototype = std::mem::take(&mut graph.nodes);
    for (group, &(x, y)) in values.iter().enumerate() {
        let base = (group * WIDTH) as NodeId;
        for mut node in prototype.iter().cloned() {
            node.id += base;
            for source in node.inputs.values_mut() {
                *source += base;
            }
            graph.nodes.push(node);
        }
        set_parameter(&mut graph, group * WIDTH, "value", x);
        set_parameter(&mut graph, group * WIDTH + 1, "value", y);
    }
    graph.next_id = graph.nodes.len() as NodeId;
    graph.validate().unwrap();
    graph
}

fn assert_phase(result: &Evaluation, values: &[(f64, f64)], dirty: Option<&[NodeId]>) {
    let count = values.len() * WIDTH;
    let computed = dirty.map_or(count, <[NodeId]>::len);
    assert!(!result.cancelled);
    assert_eq!(
        (result.computed, result.cached),
        (computed, count - computed)
    );
    assert_eq!(result.outputs.len(), count);
    assert_eq!(result.node_timings.len(), count);
    assert!(result.elapsed_ms.is_finite() && result.elapsed_ms >= 0.);

    for (group, &(x, y)) in values.iter().enumerate() {
        // Independent arithmetic oracle; do not derive expectations from the
        // evaluator, graph traversal, cached values or a second evaluation.
        let left = x + 2.;
        let right = y + 3.;
        let join = left + right;
        let branch = x * 2.;
        let expected = [
            x,
            y,
            left,
            right,
            join,
            branch,
            join + 10.,
            branch + 1.,
            0.,
            5.,
        ];
        for (offset, expected) in expected.into_iter().enumerate() {
            let id = (group * WIDTH + offset) as NodeId;
            let tree = result.outputs[&id].as_ref().unwrap();
            assert_eq!(tree.branches.len(), 1, "node {id}");
            let items = &tree.branches[&vec![0]];
            assert_eq!(items.len(), 1, "node {id}");
            assert_eq!(
                items[0].number().unwrap().to_bits(),
                expected.to_bits(),
                "node {id}"
            );
            assert_eq!(
                result.node_timings[&id].cached,
                dirty.is_some_and(|ids| !ids.contains(&id)),
                "node {id}: unexpected cache status"
            );
        }
    }
}

fn compare_fresh(
    evaluator: &mut Evaluator,
    graph: &Graph,
    values: &[(f64, f64)],
    dirty: &[NodeId],
    threads: usize,
    phase: &str,
) {
    let edited = evaluator.evaluate(graph, &|| false);
    assert_phase(&edited, values, Some(dirty));

    // Same edited graph, same thread cap, empty cache. Measure actual evaluator
    // work, not fixture construction, mutation or assertion overhead.
    let mut fresh = Evaluator::default();
    fresh.set_max_threads(threads);
    let baseline = fresh.evaluate(graph, &|| false);
    assert_phase(&baseline, values, None);
    assert_eq!(edited.outputs, baseline.outputs);
    println!(
        "incremental_1043 nodes={} workers={} phase={} fresh_count={} incremental_count={} fresh_ms={:.6} incremental_ms={:.6}",
        graph.nodes.len(),
        threads,
        phase,
        baseline.computed,
        edited.computed,
        baseline.elapsed_ms,
        edited.elapsed_ms
    );
}

fn exercise(groups: usize, threads: usize) {
    let mut values: Vec<_> = (0..groups)
        .map(|i| (i as f64 + 2., 2. * i as f64 + 5.))
        .collect();
    let mut graph = fixture(&values);
    let mut evaluator = Evaluator::default();
    evaluator.set_max_threads(threads);
    let cold = evaluator.evaluate(&graph, &|| false);
    assert_phase(&cold, &values, None);
    let warm = evaluator.evaluate(&graph, &|| false);
    assert_phase(&warm, &values, Some(&[]));
    assert_eq!(cold.outputs, warm.outputs);
    println!(
        "incremental_1043 nodes={} workers={} phase=warm fresh_count={} incremental_count={} fresh_ms={:.6} incremental_ms={:.6}",
        graph.nodes.len(),
        threads,
        cold.computed,
        warm.computed,
        cold.elapsed_ms,
        warm.elapsed_ms
    );
    drop(cold);
    drop(warm);

    // Compensating edits converge on an unchanged join, but the X-only branch
    // changes. Neither the join's children nor any other group may recompute.
    values[0].0 += 1.;
    values[0].1 -= 1.;
    set_parameter(&mut graph, 0, "value", values[0].0);
    set_parameter(&mut graph, 1, "value", values[0].1);
    compare_fresh(
        &mut evaluator,
        &graph,
        &values,
        &[0, 1, 2, 3, 4, 5, 7],
        threads,
        "compensating",
    );

    // Two disjoint edits in a single snapshot: union the dirty closures;
    // the Subtract node receives two changed inputs but its result stays zero.
    let last = groups - 1;
    let base = (last * WIDTH) as NodeId;
    values[0].0 += 1.;
    values[last].1 += 2.;
    set_parameter(&mut graph, 0, "value", values[0].0);
    set_parameter(&mut graph, last * WIDTH + 1, "value", values[last].1);
    let dirty = [
        0,
        2,
        4,
        5,
        6,
        7,
        8,
        base + 1,
        base + 3,
        base + 4,
        base + 6,
        base + 8,
    ];
    compare_fresh(&mut evaluator, &graph, &values, &dirty, threads, "disjoint");

    // Same value assignment is not a semantic change.
    set_parameter(&mut graph, 0, "value", values[0].0);
    compare_fresh(&mut evaluator, &graph, &values, &[], threads, "same_value");
}

#[test]
fn compensating_and_disjoint_edits_preserve_unaffected_cache() {
    for groups in [10, 100, 1_000] {
        for threads in [1, 4] {
            exercise(groups, threads);
        }
    }
}

#[test]
#[ignore = "repeat in release mode for timing samples"]
fn repeated_compensating_and_disjoint_edit_measurement() {
    for _ in 0..7 {
        exercise(1_000, 1);
        exercise(1_000, 4);
    }
}
