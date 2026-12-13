//! Cached results are shared with the returned `Evaluation`, not deep-copied.
//!
//! Timings print with `-- --nocapture` (no-change re-evaluation and one leaf edit
//! on 301- and 1001-node graphs where every node carries a 512-item list).
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use std::sync::Arc;
use std::time::Instant;

/// One 512-number Series, `fan` independent Add consumers and a `chain`-long
/// dependent Add chain.
fn big_graph(fan: usize, chain: usize) -> (Graph, Vec<NodeId>) {
    let mut graph = Graph::default();
    let series = graph.add(NodeKind::Series, [0., 0.]).unwrap();
    let node = graph.node_mut(series).unwrap();
    node.params.insert("count".into(), 512.);
    node.params.insert("step".into(), 0.5);
    let mut fans = Vec::new();
    for i in 0..fan {
        let id = graph.add(NodeKind::Add, [200., i as f32 * 60.]).unwrap();
        graph.connect(series, id, "a").unwrap();
        let b = i as f64;
        graph.node_mut(id).unwrap().params.insert("b".into(), b);
        fans.push(id);
    }
    let mut prev = series;
    for i in 0..chain {
        let id = graph.add(NodeKind::Add, [400. + i as f32, 0.]).unwrap();
        graph.connect(prev, id, "a").unwrap();
        graph.node_mut(id).unwrap().params.insert("b".into(), 1.);
        prev = id;
    }
    graph.validate().unwrap();
    (graph, fans)
}

fn same_bits(a: &Evaluation, b: &Evaluation) {
    assert_eq!(a.outputs.len(), b.outputs.len());
    for ((ia, ra), (ib, rb)) in a.outputs.iter().zip(&b.outputs) {
        assert_eq!(ia, ib);
        match (ra, rb) {
            (Ok(ta), Ok(tb)) => {
                assert_eq!(ta.branches.len(), tb.branches.len());
                for ((pa, va), (pb, vb)) in ta.branches.iter().zip(&tb.branches) {
                    assert_eq!(pa, pb);
                    assert_eq!(va.len(), vb.len());
                    for (x, y) in va.iter().zip(vb) {
                        match (x, y) {
                            (Value::Number(x), Value::Number(y)) => {
                                assert_eq!(x.to_bits(), y.to_bits(), "node {ia}")
                            }
                            _ => assert_eq!(x, y, "node {ia}"),
                        }
                    }
                }
            }
            (Err(ea), Err(eb)) => assert_eq!(ea, eb),
            _ => panic!("node {ia}: {ra:?} vs {rb:?}"),
        }
    }
}

#[test]
fn cache_hits_share_results_and_edits_stay_private() {
    let (mut graph, fans) = big_graph(20, 20);
    let mut ev = Evaluator::default();
    let cold = ev.evaluate(&graph, &|| false);
    let mut warm = ev.evaluate(&graph, &|| false);
    assert_eq!(warm.cached, graph.nodes.len());
    for id in cold.outputs.keys() {
        let (a, b) = (cold.outputs.get_shared(id), warm.outputs.get_shared(id));
        assert!(Arc::ptr_eq(a.unwrap(), b.unwrap()), "node {id} was copied");
    }
    same_bits(&cold, &warm);

    // A caller that edits its own evaluation copies on write; neither the earlier
    // evaluation nor the evaluator's cache sees the edit.
    let edited = fans[3];
    let Some(Ok(tree)) = warm.outputs.get_mut(&edited) else {
        panic!("missing output");
    };
    *tree = Tree::single(Value::Number(-0.));
    assert_ne!(warm.outputs[&edited], cold.outputs[&edited]);
    let again = ev.evaluate(&graph, &|| false);
    assert_eq!(again.cached, graph.nodes.len());
    same_bits(&again, &cold);
    let mut removed = again.clone();
    assert_eq!(
        removed.outputs.remove(&edited),
        Some(cold.outputs[&edited].clone())
    );
    same_bits(&ev.evaluate(&graph, &|| false), &cold);

    // One leaf edit: only that node gets a new result; the rest stay shared.
    graph
        .node_mut(edited)
        .unwrap()
        .params
        .insert("b".into(), 99.);
    let leaf = ev.evaluate(&graph, &|| false);
    assert_eq!(leaf.computed, 1);
    for id in leaf.outputs.keys() {
        let shared = Arc::ptr_eq(
            leaf.outputs.get_shared(id).unwrap(),
            cold.outputs.get_shared(id).unwrap(),
        );
        assert_eq!(shared, *id != edited, "node {id}");
    }
    same_bits(&leaf, &Evaluator::default().evaluate(&graph, &|| false));
}

#[test]
fn bench_no_change_and_leaf_edit_reevaluation() {
    fn ms(f: impl FnOnce() -> Evaluation) -> (Evaluation, f64) {
        let start = Instant::now();
        let e = f();
        (e, start.elapsed().as_secs_f64() * 1000.)
    }
    fn median(mut v: Vec<f64>) -> f64 {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    }
    for (fan, chain) in [(300, 0), (500, 500)] {
        let (mut graph, fans) = big_graph(fan, chain);
        let total = graph.nodes.len();
        let mut ev = Evaluator::default();
        let (cold, cold_ms) = ms(|| ev.evaluate(&graph, &|| false));
        assert_eq!(cold.computed, total);
        let mut warm = Vec::new();
        for _ in 0..15 {
            let (e, t) = ms(|| ev.evaluate(&graph, &|| false));
            assert_eq!(e.cached, total);
            warm.push(t);
        }
        let mut leaf = Vec::new();
        for k in 0..15 {
            let id = fans[k * 7 % fans.len()];
            let b = 1000. + k as f64;
            graph.node_mut(id).unwrap().params.insert("b".into(), b);
            let (e, t) = ms(|| ev.evaluate(&graph, &|| false));
            assert_eq!((e.computed, e.cached), (1, total - 1));
            leaf.push(t);
        }
        println!(
            "nodes={total} cold_ms={cold_ms:.2} no_change_median_ms={:.2} leaf_edit_median_ms={:.2}",
            median(warm),
            median(leaf)
        );
    }
}
