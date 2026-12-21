//! Reuse only a successfully validated topological order, never node references.
//! The graph has publicly editable fields and no trustworthy topology revision.
//! An exact, bounded structural snapshot is therefore the cache key.
use crate::model::{Graph, Node, NodeId, NodeKind};
use std::collections::BTreeMap;

// Remote channel names are the only variable-size strings retained here.
// Unusually large names still work via the original uncached path.
const MAX_REMOTE_CHANNEL_BYTES: usize = 1024 * 1024;

#[derive(Default)]
pub(super) struct OrderCache {
    entry: Option<Entry>,
    #[cfg(test)]
    sorts: usize,
}

struct Entry {
    nodes: Vec<NodeTopology>,
    // Port names come from static, validated NodeSpecs, not the editable graph.
    wires: Vec<(&'static str, NodeId)>,
    // Indices into the current graph's storage order, not serialized IDs.
    order: Vec<usize>,
}

struct NodeTopology {
    id: NodeId,
    kind: NodeKind,
    input_count: usize,
    remote: Option<(String, bool)>,
}

fn remote_signature(node: &Node) -> Option<(&str, bool)> {
    // Hidden dependencies depend on exact channel names and on whether a
    // sender/receiver is fixed. Disabled state and fixed payload do not change
    // the dependency graph (see remote_nodes::sources).
    crate::remote_nodes::is_kind(node.kind).then_some((node.script.as_str(), node.baked.is_some()))
}

impl Entry {
    fn capture(graph: &Graph, order: &[&Node]) -> Option<Self> {
        let mut nodes = Vec::with_capacity(graph.nodes.len());
        let mut wires = Vec::new();
        let mut remote_bytes = 0usize;
        for node in &graph.nodes {
            let remote = if let Some((name, fixed)) = remote_signature(node) {
                remote_bytes = remote_bytes.saturating_add(name.len());
                if remote_bytes > MAX_REMOTE_CHANNEL_BYTES {
                    return None;
                }
                Some((name.to_owned(), fixed))
            } else {
                None
            };
            nodes.push(NodeTopology {
                id: node.id,
                kind: node.kind,
                input_count: node.inputs.len(),
                remote,
            });
            for (key, &source) in &node.inputs {
                let spec = node
                    .kind
                    .spec()
                    .inputs
                    .iter()
                    .find(|spec| spec.key == key.as_str())?;
                wires.push((spec.key, source));
            }
        }
        let dense_storage = graph
            .nodes
            .iter()
            .enumerate()
            .all(|(i, node)| node.id == i as NodeId);
        let order = if dense_storage {
            order.iter().map(|node| node.id as usize).collect()
        } else {
            // Bounded by node count even for sparse IDs near u64::MAX.
            let indices: BTreeMap<_, _> = graph
                .nodes
                .iter()
                .enumerate()
                .map(|(i, node)| (node.id, i))
                .collect();
            order
                .iter()
                .map(|node| indices.get(&node.id).copied())
                .collect::<Option<Vec<_>>>()?
        };
        Some(Self {
            nodes,
            wires,
            order,
        })
    }

    fn matches_and_valid(&self, graph: &Graph) -> bool {
        if self.nodes.len() != graph.nodes.len() {
            return false;
        }
        let mut wires = self.wires.iter();
        self.nodes.iter().zip(&graph.nodes).all(|(old, node)| {
            old.id == node.id
                && old.kind == node.kind
                && old.input_count == node.inputs.len()
                && old
                    .remote
                    .as_ref()
                    .map(|(name, fixed)| (name.as_str(), *fixed))
                    == remote_signature(node)
                && node.inputs.iter().all(|(key, source)| {
                    wires.next().is_some_and(|(old_key, old_source)| {
                        *old_key == key.as_str() && old_source == source
                    })
                })
                && node
                    .validate_topology_fields(graph.next_id, node.kind.spec().inputs)
                    .is_ok()
        }) && wires.next().is_none()
    }
}

impl OrderCache {
    pub(super) fn order<'a>(&mut self, graph: &'a Graph) -> Result<Vec<&'a Node>, String> {
        if let Some(entry) = &self.entry
            && entry.matches_and_valid(graph)
        {
            return Ok(entry.order.iter().map(|&i| &graph.nodes[i]).collect());
        }

        // Re-run the original validator on any mismatch, including malformed
        // parameter/presentation fields, to preserve its exact error priority.
        // Do not retain a failed or partially validated topology.
        self.entry = None;
        #[cfg(test)]
        {
            self.sorts += 1;
        }
        let order = graph.topological_nodes()?;
        self.entry = Entry::capture(graph, &order);
        Ok(order)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Baked;
    use std::hint::black_box;
    use std::time::Instant;

    fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
        graph.add(kind, [0., 0.]).unwrap()
    }

    fn ids(cache: &mut OrderCache, graph: &Graph) -> Result<Vec<NodeId>, String> {
        cache
            .order(graph)
            .map(|nodes| nodes.into_iter().map(|node| node.id).collect())
    }

    fn compare(cache: &mut OrderCache, graph: &Graph) {
        assert_eq!(ids(cache, graph), graph.topological_order());
    }

    fn diamond() -> Graph {
        let mut graph = Graph::default();
        let root = add(&mut graph, NodeKind::Number);
        let left = add(&mut graph, NodeKind::Add);
        let right = add(&mut graph, NodeKind::Add);
        let tip = add(&mut graph, NodeKind::Add);
        add(&mut graph, NodeKind::Number); // isolated
        graph.connect(root, left, "a").unwrap();
        graph.connect(root, left, "b").unwrap(); // repeated parent
        graph.connect(root, right, "a").unwrap();
        graph.connect(left, tip, "a").unwrap();
        graph.connect(right, tip, "b").unwrap();
        graph
    }

    #[test]
    fn warm_edits_and_real_evaluator_keep_exact_order_and_values() {
        let mut graph = diamond();
        let mut evaluator = super::super::Evaluator::default();
        evaluator.set_max_threads(1);
        let first = evaluator.evaluate(&graph, &|| false);
        assert!(first.outputs.values().all(Result::is_ok));
        assert_eq!(first.computed, 5);
        assert_eq!(evaluator.order_cache.sorts, 1);
        let unchanged = evaluator.evaluate(&graph, &|| false);
        assert_eq!(unchanged.outputs, first.outputs);
        assert_eq!(unchanged.cached, 5);
        graph.nodes[0].params.insert("value".into(), 17.);
        graph.nodes[0].name = "renamed".into();
        graph.nodes[0].position = [123., -45.];
        graph.nodes[0].preview = false;
        graph.nodes[4].off = true;
        graph.next_id += 100;
        // New Graph allocation, same structure. No retained node references.
        let graph = graph.clone();
        let edited = evaluator.evaluate(&graph, &|| false);
        let mut fresh = super::super::Evaluator::default();
        fresh.set_max_threads(1);
        let expected = fresh.evaluate(&graph, &|| false);
        assert_eq!(edited.outputs, expected.outputs);
        assert_ne!(edited.outputs, first.outputs);
        assert!(!edited.cancelled);
        assert_eq!(evaluator.order_cache.sorts, 1);
        assert_eq!(
            ids(&mut evaluator.order_cache, &graph).unwrap(),
            vec![0, 4, 1, 2, 3]
        );
    }

    #[test]
    fn same_size_rewire_cycle_sparse_ids_and_node_edits_invalidate() {
        let mut graph = diamond();
        let mut cache = OrderCache::default();
        compare(&mut cache, &graph);
        compare(&mut cache, &graph);
        assert_eq!(cache.sorts, 1);

        // Keep node/wire counts unchanged but change the source and order.
        graph.nodes[1].inputs.insert("a".into(), 4);
        compare(&mut cache, &graph);
        assert_eq!(cache.sorts, 2);
        graph.nodes[1].inputs.insert("a".into(), 3);
        let failure = graph.topological_order();
        assert!(failure.is_err());
        assert_eq!(ids(&mut cache, &graph), failure);
        assert!(cache.entry.is_none());
        graph.nodes[1].inputs.insert("a".into(), 4);
        compare(&mut cache, &graph);
        assert_eq!(cache.sorts, 4);

        let sparse = |id: NodeId| NodeId::MAX - 100 + id * 3;
        for node in &mut graph.nodes {
            node.id = sparse(node.id);
            for source in node.inputs.values_mut() {
                *source = sparse(*source);
            }
        }
        graph.next_id = NodeId::MAX;
        graph.nodes.reverse();
        compare(&mut cache, &graph);
        compare(&mut cache, &graph);
        assert_eq!(cache.sorts, 5);
        graph.nodes.reverse();
        compare(&mut cache, &graph);
        assert_eq!(cache.sorts, 6);

        graph.nodes[3].inputs.remove("b");
        compare(&mut cache, &graph);
        assert_eq!(cache.sorts, 7);
        graph.nodes[1].inputs.insert("a".into(), sparse(0));
        graph.nodes.pop();
        compare(&mut cache, &graph);
        assert_eq!(cache.sorts, 8);
        graph.next_id = sparse(4);
        add(&mut graph, NodeKind::Number);
        compare(&mut cache, &graph);
        assert_eq!(cache.sorts, 9);
    }

    #[test]
    fn invalid_fields_and_wires_preserve_original_errors() {
        let graph = diamond();
        let mut cache = OrderCache::default();
        let mut malformed = Vec::new();
        let mut bad = graph.clone();
        bad.nodes[0].params.insert("value".into(), f64::NAN);
        malformed.push(bad);
        let mut bad = graph.clone();
        bad.nodes[0].params.insert("unknown".into(), 1.);
        malformed.push(bad);
        let mut bad = graph.clone();
        bad.nodes[0].position[0] = f32::INFINITY;
        malformed.push(bad);
        let mut bad = graph.clone();
        bad.nodes[0].name = "x".repeat(513);
        malformed.push(bad);
        let mut bad = graph.clone();
        bad.next_id = 4;
        malformed.push(bad);
        let mut bad = graph.clone();
        bad.nodes[1].inputs.insert("a".into(), 999);
        malformed.push(bad);
        let mut bad = graph.clone();
        bad.nodes[1].inputs.insert("unknown".into(), 0);
        malformed.push(bad);
        let mut bad = graph.clone();
        bad.nodes[4].id = 0;
        malformed.push(bad);
        let mut bad = graph.clone();
        bad.nodes[1].kind = NodeKind::Number;
        malformed.push(bad);

        for bad in malformed {
            compare(&mut cache, &graph);
            let expected = graph.topological_order().unwrap();
            assert_eq!(ids(&mut cache, &graph).unwrap(), expected);
            let error = bad.topological_order().unwrap_err();
            assert_eq!(ids(&mut cache, &bad).unwrap_err(), error);
            assert!(cache.entry.is_none());
        }
    }

    #[test]
    fn hidden_remote_channels_and_fixed_state_are_structural() {
        let mut graph = Graph::default();
        let receive = add(&mut graph, NodeKind::RemoteReceive);
        let send = add(&mut graph, NodeKind::RemoteSend);
        let source = add(&mut graph, NodeKind::Number);
        graph.nodes[0].script = "signal".into();
        graph.nodes[1].script = "signal".into();
        graph.connect(source, send, "value").unwrap();
        let mut cache = OrderCache::default();
        assert_eq!(
            ids(&mut cache, &graph).unwrap(),
            vec![source, receive, send]
        );
        compare(&mut cache, &graph);
        assert_eq!(cache.sorts, 1);

        graph.nodes[0].script = "other".into();
        assert_eq!(
            ids(&mut cache, &graph).unwrap(),
            vec![receive, source, send]
        );
        assert_eq!(cache.sorts, 2);
        graph.nodes[0].script = "signal".into();
        compare(&mut cache, &graph);
        assert_eq!(cache.sorts, 3);

        // Only topology is under test: the baked payload is deliberately not evaluated.
        let inputs = std::mem::take(&mut graph.nodes[1].inputs);
        graph.nodes[1].baked = Some(Baked {
            inputs,
            data: serde_json::Value::Null.into(),
        });
        assert_eq!(
            ids(&mut cache, &graph).unwrap(),
            vec![send, source, receive]
        );
        assert_eq!(cache.sorts, 4);
        graph.nodes[0].baked = Some(Baked {
            inputs: BTreeMap::new(),
            data: serde_json::Value::Null.into(),
        });
        assert_eq!(
            ids(&mut cache, &graph).unwrap(),
            vec![receive, send, source]
        );
        assert_eq!(cache.sorts, 5);
        graph.nodes[0].baked = None;
        let duplicate = add(&mut graph, NodeKind::RemoteSend);
        graph.node_mut(duplicate).unwrap().script = "signal".into();
        compare(&mut cache, &graph);
        assert_eq!(cache.sorts, 6);
        compare(&mut cache, &graph);
        assert_eq!(cache.sorts, 6);

        graph.nodes[0].script = "x".repeat(MAX_REMOTE_CHANNEL_BYTES + 1);
        compare(&mut cache, &graph);
        assert!(cache.entry.is_none());
        compare(&mut cache, &graph);
        assert_eq!(cache.sorts, 8);
    }

    #[test]
    fn empty_and_cancelled_evaluations_recover() {
        let mut evaluator = super::super::Evaluator::default();
        let graph = Graph::default();
        assert!(!evaluator.evaluate(&graph, &|| false).cancelled);
        assert!(!evaluator.evaluate(&graph, &|| false).cancelled);
        assert_eq!(evaluator.order_cache.sorts, 1);
        let graph = diamond();
        assert!(evaluator.evaluate(&graph, &|| true).cancelled);
        assert_eq!(evaluator.order_cache.sorts, 1);
        assert!(!evaluator.evaluate(&graph, &|| false).cancelled);
        assert_eq!(evaluator.order_cache.sorts, 2);
    }

    fn benchmark_graph(n: usize, sparse: bool) -> Graph {
        let templates = diamond();
        let id = |i: usize| {
            if sparse {
                NodeId::MAX - 100_000 + 3 * i as NodeId
            } else {
                i as NodeId
            }
        };
        let mut graph = Graph {
            next_id: if sparse { NodeId::MAX } else { n as NodeId },
            ..Graph::default()
        };
        for i in 0..n {
            let mut node = if matches!(i % 5, 0 | 4) {
                templates.nodes[0].clone()
            } else {
                templates.nodes[1].clone()
            };
            node.id = id(i);
            node.inputs.clear();
            match i % 5 {
                1 => {
                    node.inputs.insert("a".into(), id(i - 1));
                    node.inputs.insert("b".into(), id(i - 1));
                }
                2 => {
                    node.inputs.insert("a".into(), id(i - 2));
                }
                3 => {
                    node.inputs.insert("a".into(), id(i - 2));
                    node.inputs.insert("b".into(), id(i - 1));
                }
                _ => {}
            }
            graph.nodes.push(node);
        }
        if sparse {
            graph.nodes.reverse();
        }
        graph
    }

    #[test]
    #[ignore = "opt-in timing; no wall-clock threshold in CI"]
    fn benchmark_order_cache() {
        for n in [100, 1_000, 10_000] {
            for sparse in [false, true] {
                let mut graph = benchmark_graph(n, sparse);
                let root = if sparse { n - 1 } else { 0 };
                let mut cache = OrderCache::default();
                let start = Instant::now();
                black_box(cache.order(&graph).unwrap());
                let cold_ms = start.elapsed().as_secs_f64() * 1000.;
                compare(&mut cache, &graph);
                let mut baseline = Vec::new();
                let mut warm = Vec::new();
                for sample in 0..21 {
                    graph.nodes[root]
                        .params
                        .insert("value".into(), sample as f64);
                    // Alternate timing order to reduce systematic warmup bias.
                    let mut uncached = || {
                        let start = Instant::now();
                        black_box(graph.topological_nodes().unwrap());
                        baseline.push(start.elapsed());
                    };
                    let mut cached = || {
                        let start = Instant::now();
                        black_box(cache.order(&graph).unwrap());
                        warm.push(start.elapsed());
                    };
                    if sample % 2 == 0 {
                        uncached();
                        cached();
                    } else {
                        cached();
                        uncached();
                    }
                    compare(&mut cache, &graph);
                }
                baseline.sort_unstable();
                warm.sort_unstable();
                assert_eq!(cache.sorts, 1);
                let base_ms = baseline[10].as_secs_f64() * 1000.;
                let warm_ms = warm[10].as_secs_f64() * 1000.;
                println!(
                    "nodes={n} sparse={sparse} cold_ms={cold_ms:.3} uncached_p50_ms={base_ms:.3} warm_p50_ms={warm_ms:.3} ratio={:.2}",
                    base_ms / warm_ms
                );
            }
        }
    }
}
