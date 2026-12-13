//! Opt-in output-directed evaluation, separate from the editor's full-graph evaluator.
//! Inspired by Graphene's document/runtime split and output-rooted dependency pruning.
//! Keep the original graph, stable IDs, node implementations and Data Tree semantics.

use crate::engine::{Evaluation, Evaluator};
use crate::model::{Graph, NodeId};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

/// A validated, immutable view of the top-level nodes required by explicit outputs.
/// The borrow prevents edits between planning and evaluation.
#[derive(Debug)]
pub struct OutputPlan<'a> {
    graph: &'a Graph,
    targets: BTreeSet<NodeId>,
    required: BTreeSet<NodeId>,
    // The plan borrows an immutable document, so repeated evaluation can reuse
    // the same materialized graph instead of cloning its nodes and clusters.
    runtime: OnceLock<Graph>,
}

impl<'a> OutputPlan<'a> {
    /// Validate the entire document first, even if an invalid node is disconnected.
    /// All upstream wires are retained conservatively, including disabled nodes.
    pub fn compile(graph: &'a Graph, targets: &[NodeId]) -> Result<Self, String> {
        if targets.is_empty() {
            return Err("評価する出力を指定してください。".into());
        }
        graph.validate()?;
        let by_id: BTreeMap<_, _> = graph.nodes.iter().map(|node| (node.id, node)).collect();
        // Remote receivers have no explicit wire to their sender. Preserve all
        // matching sender records (including duplicates, fixed and disabled
        // senders), since both evaluation and cache keys inspect channel metadata.
        // Index once and expand each channel at most once, even for many receivers.
        let mut senders: BTreeMap<&str, Vec<NodeId>> = BTreeMap::new();
        for node in &graph.nodes {
            if node.kind == crate::model::NodeKind::RemoteSend {
                senders
                    .entry(node.script.as_str())
                    .or_default()
                    .push(node.id);
            }
        }
        let mut expanded_channels = BTreeSet::new();
        let targets: BTreeSet<_> = targets.iter().copied().collect();
        let mut required = BTreeSet::new();
        let mut pending: Vec<_> = targets.iter().copied().collect();
        while let Some(id) = pending.pop() {
            if !required.insert(id) {
                continue;
            }
            let node = by_id
                .get(&id)
                .ok_or_else(|| format!("評価対象のノード {id} が見つかりません。"))?;
            pending.extend(node.inputs.values().copied());
            if matches!(
                node.kind,
                crate::model::NodeKind::RemoteSend | crate::model::NodeKind::RemoteReceive
            ) && !node.script.trim().is_empty()
                && expanded_channels.insert(node.script.as_str())
                && let Some(ids) = senders.get(node.script.as_str())
            {
                pending.extend(ids.iter().copied());
            }
        }
        Ok(Self {
            graph,
            targets,
            required,
            runtime: OnceLock::new(),
        })
    }

    pub fn targets(&self) -> &BTreeSet<NodeId> {
        &self.targets
    }

    pub fn required_nodes(&self) -> &BTreeSet<NodeId> {
        &self.required
    }

    /// Materialize only a transient evaluation graph. Keep all cluster definitions,
    /// because nested instances refer to the document's shared definition table.
    /// Canvas annotations remain untouched in the original document.
    fn runtime_graph(&self) -> &Graph {
        self.runtime.get_or_init(|| Graph {
            nodes: self
                .graph
                .nodes
                .iter()
                .filter(|node| self.required.contains(&node.id))
                .cloned()
                .collect(),
            next_id: self.graph.next_id,
            clusters: self.graph.clusters.clone(),
            groups: Vec::new(),
            notes: Vec::new(),
        })
    }
}

/// An independent cache for explicit output requests. Do not share the editor's
/// full-graph evaluator: its eviction policy intentionally removes absent IDs.
#[derive(Default)]
pub struct DemandEvaluator {
    evaluator: Evaluator,
}

impl DemandEvaluator {
    /// Uses the existing evaluator, including its Data Tree matching, cancellation,
    /// resource limits and error propagation. Results include upstream nodes.
    ///
    /// This is an explicit alternate execution mode, not a transparent optimizer:
    /// disconnected nodes (including file/script nodes) are not evaluated, except
    /// for conservatively retained matching remote senders and their upstream wires;
    /// aggregate resource limits apply to the retained graph. Reachable nodes retain
    /// their ordinary behavior. Not an untrusted-input sandbox or a parallel executor.
    pub fn evaluate(
        &mut self,
        plan: &OutputPlan<'_>,
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Evaluation {
        self.evaluator.evaluate(plan.runtime_graph(), cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cluster::ClusterDef;
    use crate::model::{NodeKind, Tree, Value};

    fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
        graph.add(kind, [0., 0.]).unwrap()
    }

    fn number(graph: &mut Graph, value: f64) -> NodeId {
        let id = add(graph, NodeKind::Number);
        let key = NodeKind::Number.spec().inputs[0].key;
        graph.node_mut(id).unwrap().params.insert(key.into(), value);
        id
    }

    #[test]
    fn shared_dependencies_and_multiple_targets_keep_tree_paths_and_cache() {
        let mut graph = Graph::default();
        let a = number(&mut graph, 2.);
        let b = number(&mut graph, 3.);
        let sum = add(&mut graph, NodeKind::Add);
        graph.connect(a, sum, "a").unwrap();
        graph.connect(b, sum, "b").unwrap();
        let graft = add(&mut graph, NodeKind::Graft);
        graph
            .connect(sum, graft, NodeKind::Graft.spec().inputs[0].key)
            .unwrap();
        let skipped = number(&mut graph, 7.);
        let before = serde_json::to_vec(&graph).unwrap();

        let plan = OutputPlan::compile(&graph, &[graft, sum, graft]).unwrap();
        assert_eq!(plan.targets(), &BTreeSet::from([sum, graft]));
        assert_eq!(plan.required_nodes(), &BTreeSet::from([a, b, sum, graft]));
        let full = Evaluator::default().evaluate(&graph, &|| false);
        let mut demand = DemandEvaluator::default();
        let partial = demand.evaluate(&plan, &|| false);
        assert_eq!(partial.outputs.len(), 4);
        assert!(!partial.outputs.contains_key(&skipped));
        assert_eq!(partial.outputs[&sum], Ok(Tree::single(Value::Number(5.))));
        for id in plan.required_nodes() {
            assert_eq!(partial.outputs[id], full.outputs[id]);
        }
        let warm = demand.evaluate(&plan, &|| false);
        assert_eq!(warm.outputs, partial.outputs);
        assert_eq!(warm.cached, 4);
        assert_eq!(warm.computed, 0);
        assert_eq!(serde_json::to_vec(&graph).unwrap(), before);
    }

    #[test]
    fn malformed_graph_unknown_target_and_empty_request_are_rejected() {
        let mut graph = Graph::default();
        let valid = number(&mut graph, 1.);
        assert!(OutputPlan::compile(&graph, &[]).is_err());
        assert!(OutputPlan::compile(&graph, &[u64::MAX]).is_err());
        let broken = add(&mut graph, NodeKind::Add);
        graph
            .node_mut(broken)
            .unwrap()
            .inputs
            .insert("a".into(), u64::MAX);
        assert!(OutputPlan::compile(&graph, &[valid]).is_err());
    }

    #[test]
    fn reachable_errors_and_cancellation_use_existing_engine() {
        let mut graph = Graph::default();
        let numerator = number(&mut graph, 1.);
        let denominator = number(&mut graph, 0.);
        let div = add(&mut graph, NodeKind::Divide);
        graph.connect(numerator, div, "a").unwrap();
        graph.connect(denominator, div, "b").unwrap();
        let skipped = number(&mut graph, 8.);
        let plan = OutputPlan::compile(&graph, &[div]).unwrap();
        let full = Evaluator::default().evaluate(&graph, &|| false);
        let mut demand = DemandEvaluator::default();
        let stopped = demand.evaluate(&plan, &|| true);
        assert!(stopped.cancelled);
        assert!(stopped.outputs.is_empty());
        let partial = demand.evaluate(&plan, &|| false);
        assert!(partial.outputs[&div].is_err());
        assert_eq!(partial.outputs[&div], full.outputs[&div]);
        assert!(!partial.outputs.contains_key(&skipped));
    }

    #[test]
    fn cluster_definitions_and_sparse_ids_are_preserved() {
        let mut inner = Graph::default();
        let output = number(&mut inner, 12.);
        let mut graph = Graph::default();
        let removed = number(&mut graph, 9.);
        graph.remove(removed);
        let root = add(&mut graph, NodeKind::Cluster);
        graph.node_mut(root).unwrap().cluster = Some(1);
        graph.clusters.push(ClusterDef {
            id: 1,
            name: "constant".into(),
            graph: inner,
            inputs: Vec::new(),
            output,
        });
        let unrelated = number(&mut graph, 4.);
        let plan = OutputPlan::compile(&graph, &[root]).unwrap();
        assert_eq!(plan.required_nodes(), &BTreeSet::from([root]));
        let partial = DemandEvaluator::default().evaluate(&plan, &|| false);
        assert_eq!(partial.outputs[&root], Ok(Tree::single(Value::Number(12.))));
        assert!(!partial.outputs.contains_key(&unrelated));
        assert_eq!(
            partial.outputs[&root],
            Evaluator::default().evaluate(&graph, &|| false).outputs[&root]
        );
    }

    #[test]
    fn wireless_dependencies_preserve_values_and_duplicate_diagnostics() {
        let mut graph = Graph::default();
        let source = number(&mut graph, 17.);
        let sender = add(&mut graph, NodeKind::RemoteSend);
        let receiver = add(&mut graph, NodeKind::RemoteReceive);
        graph.node_mut(sender).unwrap().script = "channel".into();
        graph.node_mut(receiver).unwrap().script = "channel".into();
        graph
            .connect(source, sender, crate::remote_nodes::VALUE_KEY)
            .unwrap();
        let skipped = number(&mut graph, 42.);
        let mut demand = DemandEvaluator::default();

        {
            let plan = OutputPlan::compile(&graph, &[receiver]).unwrap();
            assert_eq!(
                plan.required_nodes(),
                &BTreeSet::from([source, sender, receiver])
            );
            let full = Evaluator::default().evaluate(&graph, &|| false);
            let result = demand.evaluate(&plan, &|| false);
            assert_eq!(
                result.outputs[&receiver],
                Ok(Tree::single(Value::Number(17.)))
            );
            assert_eq!(result.outputs[&receiver], full.outputs[&receiver]);
            assert!(!result.outputs.contains_key(&skipped));
            assert!(std::ptr::eq(plan.runtime_graph(), plan.runtime_graph()));
            let warm = demand.evaluate(&plan, &|| false);
            assert_eq!((warm.computed, warm.cached), (0, 3));
        }

        let number_key = NodeKind::Number.spec().inputs[0].key;
        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert(number_key.into(), 23.);
        {
            let plan = OutputPlan::compile(&graph, &[receiver]).unwrap();
            let updated = demand.evaluate(&plan, &|| false);
            assert_eq!(
                updated.outputs[&receiver],
                Ok(Tree::single(Value::Number(23.)))
            );
        }

        // A duplicate sender must not disappear merely because it has no wire to
        // the requested output. The full-graph duplicate diagnostic is normative.
        let duplicate = add(&mut graph, NodeKind::RemoteSend);
        graph.node_mut(duplicate).unwrap().script = "channel".into();
        graph
            .connect(skipped, duplicate, crate::remote_nodes::VALUE_KEY)
            .unwrap();
        let plan = OutputPlan::compile(&graph, &[receiver, sender]).unwrap();
        let full = Evaluator::default().evaluate(&graph, &|| false);
        let result = demand.evaluate(&plan, &|| false);
        assert!(plan.required_nodes().contains(&duplicate));
        assert!(result.outputs[&receiver].is_err());
        assert_eq!(result.outputs[&receiver], full.outputs[&receiver]);
        assert_eq!(result.outputs[&sender], full.outputs[&sender]);
    }

    #[test]
    fn wireless_disabled_sender_and_missing_input_are_not_silently_changed() {
        let mut graph = Graph::default();
        let sender = add(&mut graph, NodeKind::RemoteSend);
        let receiver = add(&mut graph, NodeKind::RemoteReceive);
        graph.node_mut(sender).unwrap().script = "channel".into();
        graph.node_mut(receiver).unwrap().script = "channel".into();
        let mut demand = DemandEvaluator::default();
        for disabled in [false, true] {
            graph.node_mut(sender).unwrap().off = disabled;
            let plan = OutputPlan::compile(&graph, &[receiver]).unwrap();
            let full = Evaluator::default().evaluate(&graph, &|| false);
            let result = demand.evaluate(&plan, &|| false);
            assert_eq!(result.outputs[&receiver], full.outputs[&receiver]);
        }
    }

    // Run with: cargo test --release --lib demand_eval_scale_benchmark -- --ignored --nocapture
    // Report real evaluator timings; the test intentionally sets no machine-specific threshold.
    #[test]
    #[ignore = "capacity benchmark; run explicitly in release mode"]
    fn demand_eval_scale_benchmark() {
        use std::time::Instant;
        for count in [100usize, 1_000, 10_000] {
            let mut graph = Graph::default();
            number(&mut graph, 1.);
            let template = graph.nodes[0].clone();
            graph.nodes = (0..count)
                .map(|i| {
                    let mut node = template.clone();
                    node.id = i as NodeId;
                    node
                })
                .collect();
            graph.next_id = count as NodeId;
            let targets: Vec<_> = (0..count as NodeId).collect();
            let mut serial = DemandEvaluator::default();
            serial.evaluator.set_max_threads(1);
            let mut parallel = DemandEvaluator::default();
            parallel.evaluator.set_max_threads(8);
            {
                let started = Instant::now();
                let plan = OutputPlan::compile(&graph, &targets).unwrap();
                let plan_ms = started.elapsed().as_secs_f64() * 1000.;
                let cold = serial.evaluate(&plan, &|| false);
                let first = parallel.evaluate(&plan, &|| false);
                assert_eq!(cold.outputs, first.outputs);
                assert_eq!((first.computed, first.cached), (count, 0));
                let warm = parallel.evaluate(&plan, &|| false);
                assert_eq!((warm.computed, warm.cached), (0, count));
                assert_eq!(first.outputs, warm.outputs);
                println!(
                    "nodes={count} plan_ms={plan_ms:.3} serial_cold_ms={:.3} parallel_cold_ms={:.3} warm_ms={:.3}",
                    cold.elapsed_ms, first.elapsed_ms, warm.elapsed_ms
                );
            }
            let number_key = NodeKind::Number.spec().inputs[0].key;
            graph
                .node_mut(0)
                .unwrap()
                .params
                .insert(number_key.into(), 2.);
            let plan = OutputPlan::compile(&graph, &targets).unwrap();
            let edited = parallel.evaluate(&plan, &|| false);
            let reference = serial.evaluate(&plan, &|| false);
            assert_eq!(edited.outputs, reference.outputs);
            assert_eq!((edited.computed, edited.cached), (1, count - 1));
            println!("nodes={count} partial_edit_ms={:.3}", edited.elapsed_ms);
        }
    }
}
