//! Dependency revision lookup and live-ID membership regression fixtures.
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, NodeId, NodeKind};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Copy, Debug)]
enum Layout {
    Dense,
    Sparse,
    Mixed,
}

impl Layout {
    fn id(self, index: usize) -> NodeId {
        let low = index as NodeId;
        let high = NodeId::MAX - 1_000_000 + low * 17;
        match self {
            Self::Dense => low,
            Self::Sparse => high,
            Self::Mixed if index.is_multiple_of(2) => high,
            Self::Mixed => low,
        }
    }
}

const LAYOUTS: [Layout; 3] = [Layout::Dense, Layout::Sparse, Layout::Mixed];

fn fixture(count: usize, layout: Layout) -> Graph {
    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph.add(NodeKind::Add, [0., 0.]).unwrap();
    let mut number = graph.nodes[0].clone();
    number.params.insert("value".into(), 2.);
    let mut add = graph.nodes[1].clone();
    add.params.insert("b".into(), 1.);
    graph.nodes = (0..count)
        .map(|index| {
            let mut node = match index % 4 {
                0 | 3 => number.clone(),
                _ => add.clone(),
            };
            node.id = layout.id(index);
            if index % 4 == 1 || index % 4 == 2 {
                node.inputs.insert("a".into(), layout.id(index - 1));
            }
            node
        })
        .collect();
    graph.next_id = graph.nodes.iter().map(|node| node.id).max().unwrap() + 1;
    if !matches!(layout, Layout::Dense) {
        graph.nodes.reverse();
    }
    graph.validate().unwrap();
    graph
}

fn evaluator() -> Evaluator {
    let mut engine = Evaluator::default();
    engine.set_max_threads(1);
    engine
}

fn scalar(run: &Evaluation, id: NodeId) -> f64 {
    run.outputs[&id].as_ref().unwrap().branches[&vec![0]][0]
        .number()
        .unwrap()
}

fn same_as_fresh(graph: &Graph, run: &Evaluation) {
    assert!(!run.cancelled);
    let fresh = evaluator().evaluate(graph, &|| false);
    assert!(!fresh.cancelled);
    assert_eq!(run.outputs, fresh.outputs);
}

fn assert_scalars(run: &Evaluation, count: usize, layout: Layout, edited: bool) {
    assert!(!run.cancelled);
    assert_eq!(run.outputs.len(), count);
    for index in 0..count {
        let original: f64 = match index % 4 {
            0 | 3 => 2.,
            1 => 3.,
            _ => 4.,
        };
        let expected = if edited && index < 3 {
            original + 1.
        } else {
            original
        };
        assert_eq!(scalar(run, layout.id(index)).to_bits(), expected.to_bits());
    }
}

#[test]
fn dependency_revision_lookup_at_three_scales() {
    for count in [100, 1_000, 10_000] {
        for layout in LAYOUTS {
            let mut graph = fixture(count, layout);
            let mut engine = evaluator();
            let cold = engine.evaluate(&graph, &|| false);
            assert_eq!((cold.computed, cold.cached), (count, 0));
            assert_scalars(&cold, count, layout, false);
            let warm = engine.evaluate(&graph, &|| false);
            assert_eq!((warm.computed, warm.cached), (0, count));
            assert_eq!(warm.outputs, cold.outputs);
            graph
                .node_mut(layout.id(0))
                .unwrap()
                .params
                .insert("value".into(), 3.);
            let edit = engine.evaluate(&graph, &|| false);
            assert_eq!((edit.computed, edit.cached), (3, count - 3));
            assert_scalars(&edit, count, layout, true);
            for index in 0..count {
                assert_eq!(edit.node_timings[&layout.id(index)].cached, index >= 3);
            }
            let fresh = evaluator().evaluate(&graph, &|| false);
            assert_eq!((fresh.computed, fresh.cached), (count, 0));
            assert!(!fresh.cancelled);
            assert_eq!(edit.outputs, fresh.outputs);
            println!(
                "revision_table nodes={count} layout={layout:?} cold_ms={:.3} warm_ms={:.3} edit_ms={:.3} fresh_edit_ms={:.3} computed={} cached={}",
                cold.elapsed_ms,
                warm.elapsed_ms,
                edit.elapsed_ms,
                fresh.elapsed_ms,
                edit.computed,
                edit.cached
            );
        }
    }
}

#[test]
fn deletion_reuse_disable_rewire_and_cancel_keep_revisions_correct() {
    for layout in LAYOUTS {
        let mut graph = fixture(100, layout);
        let mut engine = evaluator();
        let cold = engine.evaluate(&graph, &|| false);
        assert_scalars(&cold, 100, layout, false);
        let independent = layout.id(3);
        let saved = graph.node(independent).unwrap().clone();
        graph.remove(independent);
        let removed = engine.evaluate(&graph, &|| false);
        assert_eq!((removed.computed, removed.cached), (0, 99));
        assert!(!removed.outputs.contains_key(&independent));
        same_as_fresh(&graph, &removed);
        // An identical ID and key must not resurrect a cache entry removed on the prior run.
        graph.nodes.push(saved);
        graph.validate().unwrap();
        let restored = engine.evaluate(&graph, &|| false);
        assert_eq!((restored.computed, restored.cached), (1, 99));
        assert!(!restored.node_timings[&independent].cached);
        assert_scalars(&restored, 100, layout, false);
        graph.node_mut(layout.id(0)).unwrap().off = true;
        let disabled = engine.evaluate(&graph, &|| false);
        same_as_fresh(&graph, &disabled);
        assert!(disabled.node_timings[&independent].cached);
        graph.node_mut(layout.id(0)).unwrap().off = false;
        let enabled = engine.evaluate(&graph, &|| false);
        same_as_fresh(&graph, &enabled);
        assert_scalars(&enabled, 100, layout, false);
        // The new parent has the same value, so only the rewired node recomputes.
        graph
            .node_mut(layout.id(1))
            .unwrap()
            .inputs
            .insert("a".into(), independent);
        let rewired = engine.evaluate(&graph, &|| false);
        assert_eq!((rewired.computed, rewired.cached), (1, 99));
        assert_scalars(&rewired, 100, layout, false);
        graph
            .node_mut(independent)
            .unwrap()
            .params
            .insert("value".into(), 5.);
        let polls = AtomicUsize::new(0);
        let interrupted = engine.evaluate(&graph, &|| polls.fetch_add(1, Ordering::Relaxed) >= 12);
        assert!(interrupted.cancelled);
        let recovered = engine.evaluate(&graph, &|| false);
        same_as_fresh(&graph, &recovered);
        assert_eq!(
            scalar(&recovered, layout.id(2)).to_bits(),
            7.0_f64.to_bits()
        );
        let warm = engine.evaluate(&graph, &|| false);
        assert_eq!((warm.computed, warm.cached), (0, 100));
        assert_eq!(warm.outputs, recovered.outputs);
    }
}

#[test]
fn hidden_remote_source_uses_the_same_revision_lookup() {
    for layout in LAYOUTS {
        let mut graph = Graph::default();
        for kind in [
            NodeKind::Number,
            NodeKind::RemoteSend,
            NodeKind::RemoteReceive,
            NodeKind::Add,
        ] {
            graph.add(kind, [0., 0.]).unwrap();
        }
        for (index, node) in graph.nodes.iter_mut().enumerate() {
            node.id = layout.id(index);
        }
        graph.next_id = graph.nodes.iter().map(|node| node.id).max().unwrap() + 1;
        graph.nodes[0].params.insert("value".into(), 2.);
        graph.nodes[1].script = "revision-source".into();
        graph.nodes[1].inputs.insert("value".into(), layout.id(0));
        graph.nodes[2].script = "revision-source".into();
        graph.nodes[3].params.insert("b".into(), 1.);
        graph.nodes[3].inputs.insert("a".into(), layout.id(2));
        graph.validate().unwrap();
        let mut engine = evaluator();
        let initial = engine.evaluate(&graph, &|| false);
        assert_eq!(scalar(&initial, layout.id(3)).to_bits(), 3.0_f64.to_bits());
        graph.nodes[0].params.insert("value".into(), 5.);
        let edited = engine.evaluate(&graph, &|| false);
        assert_eq!((edited.computed, edited.cached), (4, 0));
        assert_eq!(scalar(&edited, layout.id(3)).to_bits(), 6.0_f64.to_bits());
        same_as_fresh(&graph, &edited);
    }
}
