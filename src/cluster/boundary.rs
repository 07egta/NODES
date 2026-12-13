//! Explicit multi-output call contract over the existing v1 Cluster executor.
//! The serialized descriptor is deliberately separate from .morph and .morphpart:
//! the graph/codec migration must own persistence and wiring of public PortIds.

use super::*;
use crate::multi_port::{PRIMARY_PORT, PortId, PortRef};

/// Public output ID is stable across presentation reordering; the inner endpoint
/// currently supports only the primary port of a v1 node.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClusterOutput {
    pub id: PortId,
    pub label: String,
    pub kind: DataType,
    pub source: PortRef,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClusterBoundary {
    pub definition: u64,
    pub outputs: Vec<ClusterOutput>,
}

pub type OutputResults = BTreeMap<PortId, Result<Tree, String>>;

impl ClusterBoundary {
    /// Lossless legacy mapping. Existing primary output is never renumbered.
    pub fn legacy(def: &ClusterDef) -> Result<Self, String> {
        let node = def.graph.node(def.output).ok_or("Missing legacy output")?;
        Ok(Self {
            definition: def.id,
            outputs: vec![ClusterOutput {
                id: PRIMARY_PORT,
                label: "Result".into(),
                kind: node.kind.spec().output,
                source: PortRef::primary(def.output),
            }],
        })
    }

    pub fn validate(&self, def: &ClusterDef) -> Result<(), String> {
        if self.definition != def.id {
            return Err("Cluster boundary belongs to another definition".into());
        }
        if self.outputs.is_empty() || self.outputs.len() > MAX_CLUSTER_NODES {
            return Err("Invalid number of cluster outputs".into());
        }
        let mut ids = BTreeSet::new();
        let mut labels = BTreeSet::new();
        let mut sources = BTreeSet::new();
        for port in &self.outputs {
            if !ids.insert(port.id)
                || !labels.insert(port.label.as_str())
                || !sources.insert(port.source)
                || port.label.trim().is_empty()
                || port.label.len() > 512
                || port.label.contains('\0')
            {
                return Err("Duplicate or invalid cluster output".into());
            }
            if port.source.port != PRIMARY_PORT {
                return Err("Secondary inner ports require the graph migration".into());
            }
            let node = def
                .graph
                .node(port.source.node)
                .ok_or("Missing internal output node")?;
            if !port.kind.accepts(node.kind.spec().output) {
                return Err("Incompatible declared output type".into());
            }
            if port.id == PRIMARY_PORT && port.source.node != def.output {
                return Err("Primary output must preserve the legacy endpoint".into());
            }
        }
        if !ids.contains(&PRIMARY_PORT) {
            return Err("Missing legacy primary output".into());
        }
        Ok(())
    }

    /// Execute a concrete live instance once and extract its declared outputs.
    ///
    /// Inputs use the existing in0..in7 slots, fan-out, defaults and upstream
    /// Tree results. Every call has a fresh invocation stack and node budget.
    /// No cache, graph mutation, second evaluator, or optimizer is introduced.
    /// Internal errors are isolated by output; the legacy evaluator remains
    /// fail-fast. Cancellation and shared resource-limit failures discard the call.
    pub fn call(
        &self,
        graph: &Graph,
        instance: NodeId,
        upstream: &BTreeMap<NodeId, Result<Tree, String>>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<OutputResults, String> {
        // A one-shot cancellation signal must not become a port-local error.
        let stopped = Cell::new(false);
        let cancel = &|| {
            let value = stopped.get() || cancel();
            stopped.set(value);
            value
        };
        engine::cancelled(cancel)?;
        graph.validate_with_cancel(cancel)?;
        let node = graph.node(instance).ok_or("Missing cluster instance")?;
        if node.kind != NodeKind::Cluster || node.cluster != Some(self.definition) {
            return Err("Node is not an instance of this cluster definition".into());
        }
        let def = find(&graph.clusters, self.definition).ok_or("Missing cluster definition")?;
        self.validate(def)?;
        engine::cancelled(cancel)?;
        if node.off {
            return Ok(self
                .outputs
                .iter()
                .map(|port| (port.id, Ok(Tree::default())))
                .collect());
        }
        if node.baked.is_some() {
            return Err("Baked v1 instance has no multi-output snapshot".into());
        }
        for key in node.inputs.keys() {
            if !(0..def.inputs.len()).any(|index| *key == format!("in{index}")) {
                return Err(format!("Unknown cluster input: {key}"));
            }
        }
        let slots = resolve_slots(def, node, upstream)?;
        let mut weight = 0usize;
        let mut checked = Vec::with_capacity(slots.len());
        for tree in slots {
            engine::cancelled(cancel)?;
            weight = weight.saturating_add(tree.weight());
            if weight > MAX_TOTAL_WEIGHT {
                return Err("Cluster inputs exceed weight limit".into());
            }
            checked.push(engine::checked_tree(tree, cancel)?);
        }
        let budget = Cell::new(MAX_CLUSTER_EVAL_NODES);
        let fatal = Cell::new(false);
        let mut stack = vec![def.id];
        let mut local = run_def_all(
            &graph.clusters,
            def,
            checked,
            RunMode {
                depth: 1,
                fatal: Some(&fatal),
                notices: None,
            },
            &mut stack,
            &budget,
            cancel,
        )?;
        let mut results = BTreeMap::new();
        for port in &self.outputs {
            engine::cancelled(cancel)?;
            let result = local
                .remove(&port.source.node)
                .ok_or_else(|| "Missing evaluated output".to_owned())
                .and_then(|value| value)
                .and_then(|tree| engine::checked_tree(tree, cancel))
                .and_then(|tree| {
                    if tree
                        .branches
                        .values()
                        .flatten()
                        .all(|value| port.kind.accepts(value.kind()))
                    {
                        Ok(tree)
                    } else {
                        Err(format!(
                            "Output {} has an incompatible value type",
                            port.label
                        ))
                    }
                });
            results.insert(port.id, result);
        }
        engine::cancelled(cancel)?;
        Ok(results)
    }
}
