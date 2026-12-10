//! Explicit, opt-in output requests. The existing PortEvaluator API stays full-graph.
use super::{Lowered, PRIMARY_PORT, PortEvaluation, PortEvaluator, PortProject, PortRef};
use crate::model::NodeId;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::AtomicBool;

/// Independent cache for partial requests. Full-graph consumers (Bake, export,
/// editor diagnostics) must continue using PortEvaluator. Unknown or side-effect
/// capable trusted graphs deliberately use full evaluation instead.
#[derive(Default)]
pub struct PortDemandEvaluator {
    partial: PortEvaluator,
    full: PortEvaluator,
    sequential_adapters: Option<BTreeMap<PortRef, NodeId>>,
}

impl PortDemandEvaluator {
    /// Validate the complete authored graph and every lowered adapter against
    /// the untrusted API boundary before pruning. Empty requests are errors.
    /// Returns requested endpoints and the upstream endpoints actually evaluated.
    /// The retained graph has its own aggregate resource budget.
    pub fn evaluate_safe(
        &mut self,
        project: &PortProject,
        requested: &[PortRef],
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<PortEvaluation, String> {
        self.run(project, requested, cancel, true)
    }

    /// Trusted documents may contain remote channels, clusters and scripts.
    /// Fall back to full evaluation whenever the complete graph fails the
    /// restricted API policy; never silently skip their effects/diagnostics.
    pub fn evaluate(
        &mut self,
        project: &PortProject,
        requested: &[PortRef],
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<PortEvaluation, String> {
        self.run(project, requested, cancel, false)
    }

    fn run(
        &mut self,
        project: &PortProject,
        requested: &[PortRef],
        cancel: &(dyn Fn() -> bool + Sync),
        safe: bool,
    ) -> Result<PortEvaluation, String> {
        let latched = AtomicBool::new(false);
        let stop = || PortEvaluator::latch_stop(&latched, cancel);
        if stop() {
            return Ok(PortEvaluator::cancelled_before_evaluation());
        }
        if requested.is_empty() {
            return Err("評価する出力ポートを指定してください。".into());
        }
        let lowered = project.lower_with_ids(requested, true, &stop);
        if stop() {
            return Ok(PortEvaluator::cancelled_before_evaluation());
        }
        let mut lowered = lowered?;
        let policy = crate::graph_api::validate_safe_with_cancel(&lowered.project.graph, &stop);
        if stop() {
            return Ok(PortEvaluator::cancelled_before_evaluation());
        }
        if let Err(error) = policy {
            return if safe {
                Err(error)
            } else {
                Ok(self.full.evaluate_lowered(lowered, &stop))
            };
        }
        // Sequential fallback IDs can shift as named requests change. Never
        // reuse entries across different endpoint-to-runtime-ID assignments.
        if !lowered.stable_adapter_ids {
            if self.sequential_adapters.as_ref() != Some(&lowered.adapters) {
                self.partial = PortEvaluator::default();
            }
            self.sequential_adapters = Some(lowered.adapters.clone());
        } else {
            self.sequential_adapters = None;
        }
        let retained = retain_upstream(&mut lowered, requested, &stop);
        if stop() {
            return Ok(PortEvaluator::cancelled_before_evaluation());
        }
        retained?;
        Ok(self.partial.evaluate_lowered(lowered, &stop))
    }
}

fn retain_upstream(
    lowered: &mut Lowered,
    requested: &[PortRef],
    stop: &dyn Fn() -> bool,
) -> Result<(), String> {
    let graph = &mut lowered.project.graph;
    let by_id: BTreeMap<_, _> = graph.nodes.iter().map(|node| (node.id, node)).collect();
    let mut pending = Vec::with_capacity(requested.len());
    for endpoint in requested {
        let id = if endpoint.port == PRIMARY_PORT {
            endpoint.node
        } else {
            *lowered
                .adapters
                .get(endpoint)
                .ok_or("missing requested adapter")?
        };
        pending.push(id);
    }
    let mut required = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if stop() {
            return Err("評価を停止しました。".into());
        }
        if required.insert(id) {
            let node = by_id.get(&id).ok_or("missing requested dependency")?;
            pending.extend(node.inputs.values().copied());
        }
    }
    graph.nodes.retain(|node| required.contains(&node.id));
    // Only the transient graph changes. Document annotations and saved IDs
    // remain intact; adapters for removed branches need not be mapped back.
    graph.groups.clear();
    graph.notes.clear();
    lowered.adapters.retain(|_, id| required.contains(id));
    Ok(())
}
