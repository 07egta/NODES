//! Cache membership pruning must not change the legacy evaluator's observable results.
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind};
use std::collections::{BTreeMap, BTreeSet};

fn groups(count: usize) -> Graph {
    assert_eq!(count % 5, 0);
    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph.add(NodeKind::Add, [0., 0.]).unwrap();
    let number = graph.nodes[0].clone();
    let add = graph.nodes[1].clone();
    graph.nodes = (0..count)
        .map(|index| {
            let role = index % 5;
            let mut node = if role == 0 || role == 3 {
                number.clone()
            } else {
                add.clone()
            };
            node.id = index as NodeId;
            if role == 0 || role == 3 {
                node.params
                    .insert("value".into(), if role == 0 { 2. } else { 7. });
            } else {
                node.params.insert("b".into(), 1.);
                node.inputs.insert("a".into(), node.id - 1);
            }
            node
        })
        .collect();
    graph.next_id = count as NodeId;
    graph.validate().unwrap();
    graph
}

fn set_number(graph: &mut Graph, id: NodeId, value: f64) {
    graph
        .node_mut(id)
        .unwrap()
        .params
        .insert("value".into(), value);
}

fn check(evaluator: &mut Evaluator, graph: &Graph, computed: &[NodeId], phase: &str) {
    let actual = evaluator.evaluate(graph, &|| false);
    let expected_computed: BTreeSet<_> = computed.iter().copied().collect();
    assert!(!actual.cancelled, "{phase}");
    assert_eq!(
        (actual.computed, actual.cached),
        (computed.len(), graph.nodes.len() - computed.len()),
        "{phase}"
    );
    assert_eq!(actual.outputs.len(), graph.nodes.len(), "{phase}");
    assert_eq!(actual.node_timings.len(), graph.nodes.len(), "{phase}");
    let mut reference = Evaluator::default();
    reference.set_max_threads(1);
    let fresh = reference.evaluate(graph, &|| false);
    assert!(!fresh.cancelled);
    assert_eq!(actual.outputs, fresh.outputs, "{phase}");

    // Independent scalar oracle, including each node's cache-hit identity.
    let by_id: BTreeMap<_, _> = graph.nodes.iter().map(|node| (node.id, node)).collect();
    for node in &graph.nodes {
        let role = node.id % 5;
        let expected = match role {
            0 | 3 => node.params["value"],
            1 | 2 => by_id[&(node.id - role)].params["value"] + role as f64,
            4 => by_id[&(node.id - 1)].params["value"] + 1.,
            _ => unreachable!(),
        };
        let tree = actual.outputs[&node.id].as_ref().unwrap();
        assert_eq!(tree.branches.len(), 1);
        let branch = &tree.branches[&vec![0]];
        assert_eq!(branch.len(), 1);
        assert_eq!(
            branch[0].number().unwrap().to_bits(),
            expected.to_bits(),
            "{phase}: node {}",
            node.id
        );
        assert_eq!(
            actual.node_timings[&node.id].cached,
            !expected_computed.contains(&node.id),
            "{phase}: node {}",
            node.id
        );
    }
    println!(
        "membership phase={phase} nodes={} computed={} cached={} elapsed_ms={:.6}",
        graph.nodes.len(),
        actual.computed,
        actual.cached,
        actual.elapsed_ms
    );
}

fn exercise(count: usize) {
    let mut graph = groups(count);
    let all: Vec<_> = graph.nodes.iter().map(|node| node.id).collect();
    let mut evaluator = Evaluator::default();
    evaluator.set_max_threads(1);
    check(&mut evaluator, &graph, &all, "cold");
    check(&mut evaluator, &graph, &[], "warm_dense");
    set_number(&mut graph, 0, 4.);
    check(&mut evaluator, &graph, &[0, 1, 2], "dense_local");

    // Remove a complete independent branch from the middle. Sorted sparse
    // membership must not retain its old cached entries.
    let middle = ((count / 10) * 5) as NodeId;
    let deleted = [middle + 3, middle + 4];
    let saved: Vec<_> = graph
        .nodes
        .iter()
        .filter(|node| deleted.contains(&node.id))
        .cloned()
        .collect();
    graph.nodes.retain(|node| !deleted.contains(&node.id));
    graph.validate().unwrap();
    check(&mut evaluator, &graph, &[], "sparse_remove");
    check(&mut evaluator, &graph, &[], "warm_sparse");
    set_number(&mut graph, 5, 8.);
    check(&mut evaluator, &graph, &[5, 6, 7], "sparse_local");
    graph.nodes.extend(saved);
    check(&mut evaluator, &graph, &deleted, "restore_reordered");

    // Remove a second independent branch from an unordered sparse graph.
    let deleted = [3, 4];
    let saved: Vec<_> = graph
        .nodes
        .iter()
        .filter(|node| deleted.contains(&node.id))
        .cloned()
        .collect();
    graph.nodes.retain(|node| !deleted.contains(&node.id));
    check(&mut evaluator, &graph, &[], "reordered_remove");
    graph.nodes.extend(saved);
    check(&mut evaluator, &graph, &deleted, "restore_again");
    graph.nodes.sort_unstable_by_key(|node| node.id);

    // Contiguous interval shrinking must remove the high-side keys.
    let tail = graph.nodes.split_off(count - 5);
    let tail_ids: Vec<_> = tail.iter().map(|node| node.id).collect();
    check(&mut evaluator, &graph, &[], "dense_shrink_high");
    graph.nodes.extend(tail);
    check(&mut evaluator, &graph, &tail_ids, "dense_restore_high");

    // Shift the contiguous interval by one whole group, leaving the cache's
    // lower-side IDs outside it. The same IDs must be cold on restoration.
    let first: Vec<_> = graph.nodes.drain(..5).collect();
    check(&mut evaluator, &graph, &[], "dense_shrink_low");
    let first_ids: Vec<_> = first.iter().map(|node| node.id).collect();
    graph.nodes.splice(..0, first);
    check(&mut evaluator, &graph, &first_ids, "dense_restore_low");

    let saved = std::mem::take(&mut graph.nodes);
    check(&mut evaluator, &graph, &[], "empty");
    graph.nodes = saved;
    check(&mut evaluator, &graph, &all, "restore_after_empty");
}

#[test]
fn cache_membership_and_local_recomputation_three_scales() {
    for count in [100, 1_000, 10_000] {
        exercise(count);
    }
}

/// Compare the same fixture on the pinned base and candidate, not just cold vs warm.
/// Each invocation prints raw samples; no wall-time threshold on shared runners.
#[test]
#[ignore = "seven paired samples per scale; run explicitly in release mode"]
fn cache_membership_timing_samples() {
    for count in [100, 1_000, 10_000] {
        println!("membership warmup nodes={count}");
        exercise(count);
        for sample in 0..7 {
            println!("membership sample={sample} nodes={count}");
            exercise(count);
        }
    }
}

#[test]
fn high_sparse_and_singleton_ids_do_not_require_dense_allocation() {
    let mut graph = groups(5);
    // Valid IDs near u64::MAX, not a huge array index. Offset is a multiple of 5
    // so the independent oracle still uses the same group layout.
    let offset = NodeId::MAX - 10;
    for node in &mut graph.nodes {
        node.id += offset;
        for source in node.inputs.values_mut() {
            *source += offset;
        }
    }
    graph.next_id = offset + 5;
    let all: Vec<_> = graph.nodes.iter().map(|node| node.id).collect();
    let mut evaluator = Evaluator::default();
    evaluator.set_max_threads(1);
    check(&mut evaluator, &graph, &all, "high_dense");
    let saved = graph.nodes.split_off(1);
    check(&mut evaluator, &graph, &[], "high_singleton");
    graph.nodes.extend(saved);
    check(&mut evaluator, &graph, &all[1..], "high_restore");
}
