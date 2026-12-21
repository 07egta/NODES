//! Incremental re-evaluation after one small parameter edit in a large graph.
//!
//! The bench prints timings (run with `--release -- --nocapture`); the
//! equivalence test checks that a long-lived evaluator that only recomputes
//! downstream nodes gives exactly the same outputs as a fresh evaluator.
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{self, Project};
use std::time::Instant;

/// One list source (512 numbers), `fan` independent list consumers and a
/// `chain`-long dependent chain. Every node carries a 512-item list.
fn big_graph(fan: usize, chain: usize) -> (Graph, Vec<NodeId>, Vec<NodeId>) {
    let mut graph = Graph::default();
    let series = graph.add(NodeKind::Series, [0., 0.]).unwrap();
    {
        let n = graph.node_mut(series).unwrap();
        n.params.insert("count".into(), 512.);
        n.params.insert("step".into(), 0.5);
    }
    let mut fans = Vec::new();
    for i in 0..fan {
        let id = graph.add(NodeKind::Add, [200., i as f32 * 60.]).unwrap();
        graph.connect(series, id, "a").unwrap();
        graph
            .node_mut(id)
            .unwrap()
            .params
            .insert("b".into(), i as f64);
        fans.push(id);
    }
    let mut chain_ids = Vec::new();
    let mut prev = series;
    for i in 0..chain {
        let id = graph
            .add(NodeKind::Add, [400. + i as f32 * 200., 0.])
            .unwrap();
        graph.connect(prev, id, "a").unwrap();
        graph.node_mut(id).unwrap().params.insert("b".into(), 1.);
        chain_ids.push(id);
        prev = id;
    }
    graph.validate().unwrap();
    (graph, fans, chain_ids)
}

fn ms(f: impl FnOnce() -> Evaluation) -> (Evaluation, f64) {
    let start = Instant::now();
    let e = f();
    (e, start.elapsed().as_secs_f64() * 1000.)
}

#[test]
fn bench_single_slider_edit_in_large_graph() {
    for (fan, chain) in [(300, 0), (500, 500)] {
        let (mut graph, fans, chain_ids) = big_graph(fan, chain);
        let total = graph.nodes.len();
        let mut ev = Evaluator::default();
        let (cold, cold_ms) = ms(|| ev.evaluate(&graph, &|| false));
        assert_eq!(cold.computed, total);
        let (warm, warm_ms) = ms(|| ev.evaluate(&graph, &|| false));
        assert_eq!(warm.cached, total);
        // Floor of the current API: every cache hit hands out an owned deep
        // copy of its Tree, so copying all outputs once is the unavoidable cost.
        let start = Instant::now();
        let copy = warm.outputs.clone();
        let copy_ms = start.elapsed().as_secs_f64() * 1000.;
        drop(copy);
        let mut leaf_ms = Vec::new();
        for k in 0..20 {
            let id = fans[k * 7 % fans.len()];
            graph
                .node_mut(id)
                .unwrap()
                .params
                .insert("b".into(), 1000. + k as f64);
            let (e, t) = ms(|| ev.evaluate(&graph, &|| false));
            // Only the edited node recomputes; every other node is a cache hit.
            assert_eq!(e.computed, 1);
            assert_eq!(e.cached, total - 1);
            leaf_ms.push(t);
        }
        leaf_ms.sort_by(f64::total_cmp);
        let mut mid_ms = f64::NAN;
        if let Some(&mid) = chain_ids.get(chain / 2) {
            graph.node_mut(mid).unwrap().params.insert("b".into(), 2.);
            let (e, t) = ms(|| ev.evaluate(&graph, &|| false));
            assert_eq!(e.computed, chain - chain / 2);
            mid_ms = t;
        }
        let (full, full_ms) = ms(|| Evaluator::default().evaluate(&graph, &|| false));
        assert_eq!(full.computed, total);
        println!(
            "nodes={total} cold_ms={cold_ms:.2} warm_ms={warm_ms:.2} copy_all_outputs_ms={copy_ms:.2} leaf_edit_median_ms={:.2} mid_chain_edit_ms={mid_ms:.2} full_ms={full_ms:.2}",
            leaf_ms[leaf_ms.len() / 2]
        );
    }
}

/// Small deterministic generator (xorshift64*), so failures reproduce.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Exact comparison: bit-equal numbers and points, so -0.0 vs 0.0 differ.
fn same_tree(a: &Tree, b: &Tree) -> bool {
    a.branches.len() == b.branches.len()
        && a.branches
            .iter()
            .zip(&b.branches)
            .all(|((pa, va), (pb, vb))| {
                pa == pb
                    && va.len() == vb.len()
                    && va.iter().zip(vb).all(|(x, y)| match (x, y) {
                        (Value::Number(x), Value::Number(y)) => x.to_bits() == y.to_bits(),
                        (Value::Point(x), Value::Point(y)) => {
                            x.iter().zip(y).all(|(x, y)| x.to_bits() == y.to_bits())
                        }
                        _ => x == y,
                    })
            })
}

fn assert_same(incremental: &Evaluation, full: &Evaluation, step: usize) {
    assert_eq!(
        incremental.outputs.keys().collect::<Vec<_>>(),
        full.outputs.keys().collect::<Vec<_>>(),
        "step {step}: node set differs"
    );
    for (id, a) in &incremental.outputs {
        match (a, &full.outputs[id]) {
            (Ok(a), Ok(b)) => assert!(same_tree(a, b), "step {step}: node {id} differs"),
            (Err(a), Err(b)) => assert_eq!(a, b, "step {step}: node {id} error differs"),
            (a, b) => panic!("step {step}: node {id}: {a:?} vs {b:?}"),
        }
    }
}

/// A mixed graph: Number parameters feed a Series, a fan-out of list nodes,
/// dependent chains and diamonds that join branches again.
fn mixed_graph(rng: &mut Rng) -> (Graph, Vec<NodeId>, Vec<NodeId>) {
    let mut graph = Graph::default();
    let numbers: Vec<NodeId> = (0..12)
        .map(|i| {
            let id = graph.add(NodeKind::Number, [0., i as f32 * 40.]).unwrap();
            graph
                .node_mut(id)
                .unwrap()
                .params
                .insert("value".into(), i as f64 * 0.25);
            id
        })
        .collect();
    let series = graph.add(NodeKind::Series, [100., 0.]).unwrap();
    graph
        .node_mut(series)
        .unwrap()
        .params
        .insert("count".into(), 200.);
    graph.connect(numbers[0], series, "start").unwrap();
    graph.connect(numbers[1], series, "step").unwrap();
    let mut pool = vec![series];
    let kinds = [NodeKind::Add, NodeKind::Subtract, NodeKind::Multiply];
    let mut ops = Vec::new();
    for i in 0..320 {
        let kind = kinds[rng.below(kinds.len())];
        let id = graph.add(kind, [200. + i as f32, 0.]).unwrap();
        // Chains and fan-out: the first input comes from any earlier list node.
        let a = pool[rng.below(pool.len())];
        graph.connect(a, id, "a").unwrap();
        // The second input is a Number, another list node (diamond) or a param.
        match rng.below(3) {
            0 => graph
                .connect(numbers[rng.below(numbers.len())], id, "b")
                .unwrap(),
            1 => graph.connect(pool[rng.below(pool.len())], id, "b").unwrap(),
            _ => {
                graph
                    .node_mut(id)
                    .unwrap()
                    .params
                    .insert("b".into(), (rng.below(9) as f64 - 4.) * 0.5);
            }
        }
        pool.push(id);
        ops.push(id);
    }
    graph.validate().unwrap();
    (graph, numbers, ops)
}

#[test]
fn incremental_results_equal_full_reevaluation_after_random_edits() {
    for seed in [0x9E37_79B9_7F4A_7C15u64, 0xD1B5_4A32_D192_ED03] {
        let mut rng = Rng(seed);
        let (mut graph, numbers, ops) = mixed_graph(&mut rng);
        let total = graph.nodes.len();
        let mut ev = Evaluator::default();
        let first = ev.evaluate(&graph, &|| false);
        assert_same(&first, &Evaluator::default().evaluate(&graph, &|| false), 0);
        let mut recomputed = 0usize;
        let steps = 150;
        for step in 1..=steps {
            // Mostly single Number edits; sometimes a node parameter, a value
            // that does not change, a signed zero or a disabled node.
            match rng.below(10) {
                0..=5 => {
                    let id = numbers[rng.below(numbers.len())];
                    let v = (rng.below(41) as f64 - 20.) * 0.125;
                    graph.node_mut(id).unwrap().params.insert("value".into(), v);
                }
                6 => {
                    let id = numbers[rng.below(numbers.len())];
                    let v = if rng.below(2) == 0 { 0.0 } else { -0.0 };
                    graph.node_mut(id).unwrap().params.insert("value".into(), v);
                }
                7 => {
                    let id = ops[rng.below(ops.len())];
                    let v = (rng.below(9) as f64 - 4.) * 0.5;
                    graph.node_mut(id).unwrap().params.insert("b".into(), v);
                }
                8 => {
                    let id = ops[rng.below(ops.len())];
                    let node = graph.node_mut(id).unwrap();
                    node.off = !node.off;
                }
                _ => {} // no edit at all: everything must be a cache hit
            }
            let incremental = ev.evaluate(&graph, &|| false);
            let full = Evaluator::default().evaluate(&graph, &|| false);
            assert!(!incremental.cancelled && !full.cancelled);
            assert_same(&incremental, &full, step);
            assert!(incremental.computed <= full.computed);
            recomputed += incremental.computed;
        }
        // The incremental evaluator must actually skip work, not recompute all.
        assert!(
            recomputed < total * steps / 2,
            "recomputed {recomputed} of {} node evaluations",
            total * steps
        );
    }
}

/// Remote sender/receiver pairs add hidden (wire-less) dependencies.
fn add_remote_pairs(graph: &mut Graph, rng: &mut Rng, sources: &[NodeId]) -> Vec<NodeId> {
    let mut remotes = Vec::new();
    for (i, channel) in ["p", "q", "r"].into_iter().enumerate() {
        let send = graph
            .add(NodeKind::RemoteSend, [900., i as f32 * 80.])
            .unwrap();
        graph.node_mut(send).unwrap().script = channel.into();
        graph
            .connect(sources[rng.below(sources.len())], send, "value")
            .unwrap();
        let receive = graph
            .add(NodeKind::RemoteReceive, [1000., i as f32 * 80.])
            .unwrap();
        graph.node_mut(receive).unwrap().script = channel.into();
        let user = graph
            .add(NodeKind::Divide, [1100., i as f32 * 80.])
            .unwrap();
        graph.connect(receive, user, "a").unwrap();
        remotes.extend([send, receive, user]);
    }
    graph.validate().unwrap();
    remotes
}

/// Same equivalence check for structural edits: wires added/removed, nodes
/// deleted and inserted, remote channels renamed, Undo/Redo to older graph
/// snapshots and loading a project (a save/load round trip, or a different
/// project whose node IDs overlap with the cached ones).
#[test]
fn incremental_results_equal_full_reevaluation_after_structural_edits_undo_and_load() {
    for seed in [
        0x2545_F491_4F6C_DD1Du64,
        0x94D0_49BB_1331_11EB,
        0xBF58_476D_1CE4_E5B9,
    ] {
        let mut rng = Rng(seed);
        let (mut graph, _, _) = mixed_graph(&mut rng);
        let sources: Vec<NodeId> = graph.nodes.iter().map(|n| n.id).collect();
        add_remote_pairs(&mut graph, &mut rng, &sources);
        let (other, _, _) = mixed_graph(&mut Rng(seed ^ 0x5555));
        let mut history: Vec<Graph> = vec![graph.clone()];
        let mut cursor = 0usize;
        let mut ev = Evaluator::default();
        assert_same(
            &ev.evaluate(&graph, &|| false),
            &Evaluator::default().evaluate(&graph, &|| false),
            0,
        );
        let mut recomputed = 0usize;
        let mut possible = 0usize;
        let steps = 120;
        for step in 1..=steps {
            let ids: Vec<NodeId> = graph.nodes.iter().map(|n| n.id).collect();
            let pick = |rng: &mut Rng| ids[rng.below(ids.len())];
            let mut edited = true;
            match rng.below(12) {
                // Rewire an input of a random node from a random node; a
                // cycle or type mismatch is simply rejected, as in the canvas.
                0 | 1 => {
                    let to = pick(&mut rng);
                    let from = pick(&mut rng);
                    let input = ["a", "b", "value", "step", "start"][rng.below(5)];
                    let known = graph.node(to).unwrap().kind.spec().inputs;
                    if known.iter().any(|p| p.key == input) {
                        edited = graph.connect(from, to, input).is_ok();
                    } else {
                        edited = false;
                    }
                }
                2 => {
                    let to = pick(&mut rng);
                    let input = ["a", "b", "value"][rng.below(3)];
                    edited = graph.node(to).unwrap().inputs.contains_key(input);
                    graph.disconnect(to, input);
                }
                3 => graph.remove(pick(&mut rng)),
                4 => {
                    let kind = [NodeKind::Add, NodeKind::Divide, NodeKind::Number][rng.below(3)];
                    let id = graph.add(kind, [0., 0.]).unwrap();
                    if kind != NodeKind::Number {
                        let _ = graph.connect(pick(&mut rng), id, "a");
                    }
                }
                5 => {
                    let remotes: Vec<NodeId> = graph
                        .nodes
                        .iter()
                        .filter(|n| {
                            matches!(n.kind, NodeKind::RemoteSend | NodeKind::RemoteReceive)
                        })
                        .map(|n| n.id)
                        .collect();
                    edited = !remotes.is_empty()
                        && nodes::remote_nodes::set_channel(
                            &mut graph,
                            remotes[rng.below(remotes.len())],
                            ["p", "q", "r", "s"][rng.below(4)],
                        )
                        .is_ok();
                }
                6 | 7 => {
                    let id = pick(&mut rng);
                    let node = graph.node_mut(id).unwrap();
                    match node.kind {
                        NodeKind::Number => {
                            let v = (rng.below(41) as f64 - 20.) * 0.125;
                            node.params.insert("value".into(), v);
                        }
                        // Only kinds with a numeric "b" input (Add, Divide,
                        // ...) take that parameter; remote nodes do not.
                        kind if rng.below(4) == 0
                            || !kind
                                .spec()
                                .inputs
                                .iter()
                                .any(|p| p.key == "b" && p.default.is_some()) =>
                        {
                            node.off = !node.off
                        }
                        _ => {
                            let v = (rng.below(9) as f64 - 4.) * 0.5;
                            node.params.insert("b".into(), v);
                        }
                    }
                }
                // Undo / Redo: jump to an older or newer snapshot.
                8 => {
                    edited = false;
                    if cursor > 0 {
                        cursor -= 1 + rng.below(cursor.min(3));
                        graph = history[cursor].clone();
                    }
                }
                9 => {
                    edited = false;
                    if cursor + 1 < history.len() {
                        cursor += 1;
                        graph = history[cursor].clone();
                    }
                }
                // Loading: a save/load round trip of the same work, or
                // opening a different work that reuses the same node IDs.
                10 => {
                    let project = Project::new("incremental", graph.clone());
                    let bytes = persistence::encode_normal_copy(&project).unwrap();
                    graph = persistence::decode_project(&bytes).unwrap().graph;
                    edited = false;
                }
                _ => {
                    graph = if rng.below(2) == 0 {
                        other.clone()
                    } else {
                        history[rng.below(history.len())].clone()
                    };
                }
            }
            if edited {
                history.truncate(cursor + 1);
                history.push(graph.clone());
                cursor = history.len() - 1;
            }
            graph.validate().unwrap();
            let incremental = ev.evaluate(&graph, &|| false);
            let full = Evaluator::default().evaluate(&graph, &|| false);
            assert!(!incremental.cancelled && !full.cancelled);
            assert_same(&incremental, &full, step);
            assert!(incremental.computed <= full.computed);
            recomputed += incremental.computed;
            possible += full.computed;
        }
        assert!(
            recomputed < possible / 2,
            "recomputed {recomputed} of {possible} node evaluations"
        );
    }
}
