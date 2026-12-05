//! Opt-in output-directed evaluation, separate from the editor's full-graph evaluator.
//! Inspired by Graphene's document/runtime split and output-rooted dependency pruning.
//! Keep the original graph, stable IDs, node implementations and Data Tree semantics.

use crate::engine::{Evaluation, Evaluator};
use crate::model::{Graph, NodeId, NodeKind};
use std::collections::{BTreeMap, BTreeSet};

/// A validated, immutable view of the top-level nodes required by explicit outputs.
/// The borrow prevents edits between planning and evaluation.
#[derive(Debug)]
pub struct OutputPlan<'a> {
    graph: &'a Graph,
    targets: BTreeSet<NodeId>,
    required: BTreeSet<NodeId>,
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
        // Wireless dependencies are not represented by ordinary wires. Retain
        // all same-channel senders (including duplicate/disabled ones), because
        // their presence changes the evaluator's result and diagnostics.
        let mut senders: BTreeMap<&str, Vec<NodeId>> = BTreeMap::new();
        for node in &graph.nodes {
            if node.kind == NodeKind::RemoteSend {
                senders.entry(node.script.as_str()).or_default().push(node.id);
            }
        }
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
            if matches!(node.kind, NodeKind::RemoteSend | NodeKind::RemoteReceive)
                && let Some(channel_senders) = senders.get(node.script.as_str())
            {
                pending.extend(channel_senders.iter().copied());
            }
        }
        Ok(Self {
            graph,
            targets,
            required,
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
    fn runtime_graph(&self) -> Graph {
        Graph {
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
        }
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
    /// disconnected nodes (including file/script nodes) are not evaluated and
    /// aggregate resource limits apply to the retained graph. Reachable nodes retain
    /// their ordinary behavior. Not an untrusted-input sandbox or a parallel executor.
    pub fn evaluate(
        &mut self,
        plan: &OutputPlan<'_>,
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Evaluation {
        self.evaluator.evaluate(&plan.runtime_graph(), cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cluster::ClusterDef;
    use crate::model::{Tree, Value};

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
    fn wireless_dependencies_match_full_evaluation_and_track_edits() {
        let mut graph = Graph::default();
        let source = number(&mut graph, 2.);
        let sender = add(&mut graph, NodeKind::RemoteSend);
        let receiver = add(&mut graph, NodeKind::RemoteReceive);
        let skipped = number(&mut graph, 8.);
        for id in [sender, receiver] {
            crate::remote_nodes::set_channel(&mut graph, id, "shared").unwrap();
        }
        graph.connect(source, sender, crate::remote_nodes::VALUE_KEY).unwrap();

        let mut demand = DemandEvaluator::default();
        for value in [2., 7.] {
            let key = NodeKind::Number.spec().inputs[0].key;
            graph.node_mut(source).unwrap().params.insert(key.into(), value);
            let plan = OutputPlan::compile(&graph, &[receiver]).unwrap();
            assert_eq!(plan.required_nodes(), &BTreeSet::from([source, sender, receiver]));
            let partial = demand.evaluate(&plan, &|| false);
            let full = Evaluator::default().evaluate(&graph, &|| false);
            assert_eq!(partial.outputs[&receiver], Ok(Tree::single(Value::Number(value))));
            assert_eq!(partial.outputs[&receiver], full.outputs[&receiver]);
            assert!(!partial.outputs.contains_key(&skipped));
            let warm = demand.evaluate(&plan, &|| false);
            assert_eq!(warm.computed, 0);
            assert_eq!(warm.cached, 3);
        }
    }

    #[test]
    fn wireless_duplicate_sender_diagnostics_are_not_pruned() {
        let mut graph = Graph::default();
        let source = number(&mut graph, 2.);
        let sender = add(&mut graph, NodeKind::RemoteSend);
        let duplicate = add(&mut graph, NodeKind::RemoteSend);
        let receiver = add(&mut graph, NodeKind::RemoteReceive);
        for id in [sender, duplicate, receiver] {
            crate::remote_nodes::set_channel(&mut graph, id, "shared").unwrap();
        }
        for id in [sender, duplicate] {
            graph.connect(source, id, crate::remote_nodes::VALUE_KEY).unwrap();
        }
        let plan = OutputPlan::compile(&graph, &[receiver]).unwrap();
        assert!(plan.required_nodes().contains(&duplicate));
        let partial = DemandEvaluator::default().evaluate(&plan, &|| false);
        let full = Evaluator::default().evaluate(&graph, &|| false);
        assert!(partial.outputs[&receiver].is_err());
        assert_eq!(partial.outputs[&receiver], full.outputs[&receiver]);
        assert_eq!(partial.outputs[&sender], full.outputs[&sender]);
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
}
