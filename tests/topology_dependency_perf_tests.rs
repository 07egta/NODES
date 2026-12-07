//! Independent dependency-only fixtures; no evaluator or GPU timing.
use nodes::model::{Graph, MAX_NODES, NodeId, NodeKind};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Instant;

fn fixture_id(index: usize, sparse: bool) -> NodeId {
    if sparse {
        NodeId::MAX - (MAX_NODES - index) as NodeId * 17
    } else {
        index as NodeId
    }
}

fn fixture(count: usize, sparse: bool) -> Graph {
    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph.add(NodeKind::Add, [0., 0.]).unwrap();
    let number = graph.nodes[0].clone();
    let add = graph.nodes[1].clone();
    let id = |index| fixture_id(index, sparse);
    // Four-node groups with duplicate ports, fan-out, fan-in and
    // cross-group edges. Build directly to exclude per-edit validation.
    graph.nodes = (0..count)
        .map(|index| {
            let root = index - index % 4;
            let mut node = if index == root {
                number.clone()
            } else {
                add.clone()
            };
            node.id = id(index);
            let parents = match index % 4 {
                1 => Some((root, root)),
                2 => Some((root, if root == 0 { root } else { root - 1 })),
                3 => Some((index - 2, index - 1)),
                _ => None,
            };
            if let Some((a, b)) = parents {
                node.inputs.insert("a".into(), id(a));
                node.inputs.insert("b".into(), id(b));
            }
            node
        })
        .collect();
    graph.next_id = if sparse { NodeId::MAX } else { count as NodeId };
    if sparse {
        graph.nodes.reverse();
    }
    graph
}

// Deliberately count every wire in a map-based FIFO Kahn reference.
// This oracle does not share the compact adjacency or its deduplication.
fn reference_order(graph: &Graph) -> Vec<NodeId> {
    let mut children: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
    let mut degrees = BTreeMap::new();
    let mut nodes: Vec<_> = graph.nodes.iter().collect();
    nodes.sort_unstable_by_key(|node| node.id);
    for node in nodes {
        degrees.insert(node.id, node.inputs.len());
        for &parent in node.inputs.values() {
            children.entry(parent).or_default().push(node.id);
        }
    }
    let mut ready: VecDeque<_> = degrees
        .iter()
        .filter_map(|(&id, &degree)| (degree == 0).then_some(id))
        .collect();
    let mut order = Vec::new();
    while let Some(id) = ready.pop_front() {
        order.push(id);
        if let Some(next) = children.get(&id) {
            for child in next {
                let degree = degrees.get_mut(child).unwrap();
                *degree -= 1;
                if *degree == 0 {
                    ready.push_back(*child);
                }
            }
        }
    }
    assert_eq!(order.len(), graph.nodes.len());
    order
}

#[test]
fn large_topology_and_selection_match_independent_expectations() {
    for count in [100, 1_000, 10_000, MAX_NODES] {
        for sparse in [false, true] {
            let graph = fixture(count, sparse);
            let expected_order = reference_order(&graph);
            let id = |index| fixture_id(index, sparse);
            let selected: BTreeSet<_> = (0..count)
                .filter(|index| index % 2 == 1)
                .map(id)
                .collect();
            let expected_upstream: BTreeSet<_> = (0..count)
                .filter(|index| index % 2 == 0)
                .map(id)
                .collect();
            let expected_downstream: BTreeSet<_> = (4..count)
                .filter(|index| index % 4 == 2)
                .map(id)
                .collect();

            let start = Instant::now();
            let order = graph.topological_order().unwrap();
            let topology = start.elapsed();
            let start = Instant::now();
            let upstream = graph.direct_upstream(&selected);
            let upstream_time = start.elapsed();
            let start = Instant::now();
            let downstream = graph.direct_downstream(&selected);
            let downstream_time = start.elapsed();

            assert_eq!(order, expected_order);
            assert_eq!(upstream, expected_upstream);
            assert_eq!(downstream, expected_downstream);
            println!(
                "nodes={count} sparse={sparse} topology_ms={:.3} upstream_ms={:.3} downstream_ms={:.3}",
                topology.as_secs_f64() * 1_000.,
                upstream_time.as_secs_f64() * 1_000.,
                downstream_time.as_secs_f64() * 1_000.
            );
        }
    }
}

#[test]
fn missing_sources_and_empty_selections_keep_existing_semantics() {
    let mut graph = fixture(4, false);
    let empty = BTreeSet::new();
    assert!(graph.direct_upstream(&empty).is_empty());
    assert!(graph.direct_downstream(&empty).is_empty());
    assert!(Graph::default().topological_order().unwrap().is_empty());

    graph.nodes[1].inputs.insert("b".into(), NodeId::MAX);
    assert_eq!(
        graph.direct_upstream(&BTreeSet::from([1])),
        BTreeSet::from([0])
    );
    assert!(graph.topological_order().is_err());

    let mut graph = fixture(4, false);
    graph.nodes[1].inputs.insert("a".into(), 3);
    assert!(graph.topological_order().unwrap_err().contains("循環"));

    let mut graph = fixture(4, false);
    graph.nodes[1].id = graph.nodes[0].id;
    assert!(graph.topological_order().unwrap_err().contains("重複"));
}

#[test]
fn hidden_dependency_and_repeated_ports_keep_order_and_rollback() {
    let mut graph = Graph::default();
    let receiver = graph.add(NodeKind::RemoteReceive, [0., 0.]).unwrap();
    let add = graph.add(NodeKind::Add, [0., 0.]).unwrap();
    let sender = graph.add(NodeKind::RemoteSend, [0., 0.]).unwrap();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph.node_mut(receiver).unwrap().script = "channel".into();
    graph.node_mut(sender).unwrap().script = "channel".into();
    graph.connect(number, sender, "value").unwrap();
    graph.connect(receiver, add, "a").unwrap();
    graph.connect(receiver, add, "b").unwrap();

    assert_eq!(
        graph.topological_order().unwrap(),
        [number, receiver, sender, add]
    );
    let before = graph.clone();
    assert!(graph.connect(add, sender, "value").is_err());
    assert_eq!(graph, before);
}
