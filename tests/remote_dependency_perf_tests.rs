//! Incremental evaluation contracts for disconnected wireless dependency groups.
//! Copy this unchanged test to the base checkout for a paired release comparison.
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, NodeId, NodeKind};

fn groups(count: usize) -> Graph {
    assert!(count >= 5 && count.is_multiple_of(5));
    let mut graph = Graph::default();
    for kind in [
        NodeKind::Number,
        NodeKind::RemoteSend,
        NodeKind::RemoteReceive,
        NodeKind::Add,
        NodeKind::Number,
    ] {
        graph.add(kind, [0., 0.]).unwrap();
    }
    let prototypes = graph.nodes.clone();
    graph.nodes = (0..count / 5)
        .flat_map(|group| {
            let base = (group * 5) as NodeId;
            let mut nodes = prototypes.clone();
            for (offset, node) in nodes.iter_mut().enumerate() {
                node.id = base + offset as NodeId;
            }
            let channel = format!("channel-{group}");
            nodes[0].params.insert("value".into(), 2.);
            nodes[1].script = channel.clone();
            nodes[1].inputs.insert("value".into(), base);
            nodes[2].script = channel;
            nodes[3].inputs.insert("a".into(), base + 2);
            nodes[3].params.insert("b".into(), 1.);
            nodes[4].params.insert("value".into(), 19.);
            nodes
        })
        .collect();
    graph.next_id = count as NodeId;
    graph.validate().unwrap();
    graph
}

fn number(evaluation: &Evaluation, id: NodeId) -> f64 {
    evaluation.outputs[&id].as_ref().unwrap().branches[&vec![0]][0]
        .number()
        .unwrap()
}

fn assert_fresh(graph: &Graph, evaluator: &mut Evaluator) -> Evaluation {
    let actual = evaluator.evaluate(graph, &|| false);
    let mut reference = Evaluator::default();
    reference.set_max_threads(1);
    let expected = reference.evaluate(graph, &|| false);
    assert!(!actual.cancelled);
    assert_eq!(actual.outputs, expected.outputs);
    actual
}

#[test]
fn wireless_slider_recomputes_only_one_group_at_three_scales() {
    for count in [100, 1_000, 10_000] {
        let mut graph = groups(count);
        let mut evaluator = Evaluator::default();
        evaluator.set_max_threads(1);
        let cold = evaluator.evaluate(&graph, &|| false);
        assert_eq!((cold.computed, cold.cached), (count, 0));
        assert!(cold.outputs.values().all(Result::is_ok));
        let warm = evaluator.evaluate(&graph, &|| false);
        assert_eq!((warm.computed, warm.cached), (0, count));
        assert_eq!(cold.outputs, warm.outputs);
        for group in 0..count / 5 {
            let base = (group * 5) as NodeId;
            assert_eq!(number(&warm, base + 3), 3.);
            assert_eq!(number(&warm, base + 4), 19.);
        }

        let edited_group = count / 10;
        let source = (edited_group * 5) as NodeId;
        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("value".into(), 8.);
        let edited = assert_fresh(&graph, &mut evaluator);
        assert_eq!((edited.computed, edited.cached), (4, count - 4));
        for (id, timing) in &edited.node_timings {
            assert_eq!(timing.cached, *id < source || *id >= source + 4);
        }
        assert_eq!(edited.node_timings.len(), count);
        for group in 0..count / 5 {
            let base = (group * 5) as NodeId;
            let expected = if group == edited_group { 9. } else { 3. };
            assert_eq!(number(&edited, base + 3), expected);
            assert_eq!(number(&edited, base + 4), 19.);
        }
        let settled = evaluator.evaluate(&graph, &|| false);
        assert_eq!((settled.computed, settled.cached), (0, count));
        assert_eq!(settled.outputs, edited.outputs);
        println!(
            "wireless nodes={count} cold_ms={:.3} warm_ms={:.3} edit_ms={:.3} computed={} cached={}",
            cold.elapsed_ms, warm.elapsed_ms, edited.elapsed_ms, edited.computed, edited.cached
        );
    }
}

#[test]
fn channel_edits_duplicates_disable_and_rewire_invalidate_only_valid_results() {
    let mut graph = groups(10);
    graph.nodes[5].params.insert("value".into(), 7.);
    let mut evaluator = Evaluator::default();
    let first = assert_fresh(&graph, &mut evaluator);
    assert_eq!(number(&first, 3), 3.);
    assert_eq!(number(&first, 8), 8.);

    // A receiver can switch channels even though it has no explicit input wire.
    graph.nodes[2].script = "channel-1".into();
    let switched = assert_fresh(&graph, &mut evaluator);
    assert_eq!(number(&switched, 2), 7.);
    assert_eq!(number(&switched, 3), 8.);
    assert_eq!((switched.computed, switched.cached), (2, 8));

    // The disabled duplicate must still count, not silently win or disappear.
    graph.nodes[2].script = "channel-0".into();
    graph.nodes[6].script = "channel-0".into();
    graph.nodes[6].off = true;
    let duplicate = assert_fresh(&graph, &mut evaluator);
    assert!(
        duplicate.outputs[&2]
            .as_ref()
            .is_err_and(|message| message.contains("2個"))
    );
    assert!(duplicate.outputs[&7].is_err());
    graph.nodes[6].script = "channel-1".into();
    graph.nodes[6].off = false;
    assert_eq!(number(&assert_fresh(&graph, &mut evaluator), 3), 3.);

    graph.nodes[1].off = true;
    let disabled = assert_fresh(&graph, &mut evaluator);
    assert_eq!(disabled.outputs[&2].as_ref().unwrap().item_count(), 0);
    graph.nodes[1].off = false;
    graph.nodes[1].inputs.insert("value".into(), 5);
    let rewired = assert_fresh(&graph, &mut evaluator);
    assert_eq!(number(&rewired, 2), 7.);
    assert_eq!(number(&rewired, 3), 8.);

    // Fixed senders are themselves the hidden source; changing their former
    // input must not dirty the receivers. Unfix restores the live dependency.
    graph
        .bake_node(1, rewired.outputs[&1].as_ref().unwrap())
        .unwrap();
    let fixed = assert_fresh(&graph, &mut evaluator);
    assert_eq!(number(&fixed, 3), 8.);
    graph.nodes[5].params.insert("value".into(), 11.);
    let fixed_edit = assert_fresh(&graph, &mut evaluator);
    assert_eq!(number(&fixed_edit, 3), 8.);
    assert!(fixed_edit.node_timings[&2].cached);
    assert!(fixed_edit.node_timings[&3].cached);
    graph.unbake_node(1).unwrap();
    assert_eq!(number(&assert_fresh(&graph, &mut evaluator), 3), 12.);

    // A fixed receiver has no hidden dependency at all.
    let live = assert_fresh(&graph, &mut evaluator);
    graph
        .bake_node(2, live.outputs[&2].as_ref().unwrap())
        .unwrap();
    graph.nodes[5].params.insert("value".into(), 13.);
    assert_eq!(number(&assert_fresh(&graph, &mut evaluator), 3), 12.);
    graph.unbake_node(2).unwrap();
    assert_eq!(number(&assert_fresh(&graph, &mut evaluator), 3), 14.);

    // A hidden dependency can close a cycle. It must still be rejected.
    graph.nodes[1].inputs.insert("value".into(), 2);
    assert!(graph.topological_order().is_err());
    let invalid = evaluator.evaluate(&graph, &|| false);
    assert!(invalid.outputs.values().all(Result::is_err));
    graph.nodes[1].inputs.insert("value".into(), 0);
    let recovered = assert_fresh(&graph, &mut evaluator);
    assert_eq!(number(&recovered, 3), 3.);

    // Missing and blank names remain distinct diagnostics, including whitespace.
    graph.nodes[2].script = "unpublished".into();
    let missing = assert_fresh(&graph, &mut evaluator);
    assert!(
        missing.outputs[&2]
            .as_ref()
            .is_err_and(|message| message.contains("ありません"))
    );
    graph.nodes[2].script = "  ".into();
    let blank = assert_fresh(&graph, &mut evaluator);
    assert!(
        blank.outputs[&2]
            .as_ref()
            .is_err_and(|message| message.contains("送信名を入力"))
    );
    graph.nodes[2].script = "channel-0".into();
    graph.nodes.reverse();
    assert_eq!(number(&assert_fresh(&graph, &mut evaluator), 3), 3.);
}
