//! Experimental explicit-endpoint graph and migration bridge.
//!
//! PortRef and PRIMARY_PORT retain the contract proposed in Mission 11 (#14/#17).
//! The current engine still uses one Tree per NodeId. Until every editor, cluster
//! and serializer is port-aware, secondary point outputs are lowered to existing
//! PointComponent kernels in a transient graph, never written into the document.
use crate::engine::{Evaluator, NodeTiming};
use crate::model::{DataType, NodeId, NodeKind, Tree};
use crate::persistence::{self, MAX_PROJECT_BYTES, Project};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};

pub type PortId = u32;
pub const PRIMARY_PORT: PortId = 0;
pub const X_PORT: PortId = 1;
pub const Y_PORT: PortId = 2;
pub const Z_PORT: PortId = 3;
pub const PORT_SCHEMA_VERSION: u32 = 2;
const FORMAT: &str = "nodes-port-graph";
const MAX_WIRES: usize = 65_536;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortRef {
    pub node: NodeId,
    pub port: PortId,
}

impl PortRef {
    pub const fn primary(node: NodeId) -> Self {
        Self {
            node,
            port: PRIMARY_PORT,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct OutputPort {
    pub id: PortId,
    pub label: &'static str,
    pub kind: DataType,
}

/// Primary output identity and type never change. Existing point-producing
/// components additionally expose stable, typed coordinate projections.
pub fn declared_outputs(kind: NodeKind) -> Vec<OutputPort> {
    let output = kind.spec().output;
    let mut ports = vec![OutputPort {
        id: PRIMARY_PORT,
        label: "Result",
        kind: output,
    }];
    if output == DataType::Point {
        ports.extend(
            [(X_PORT, "X"), (Y_PORT, "Y"), (Z_PORT, "Z")].map(|(id, label)| OutputPort {
                id,
                label,
                kind: DataType::Number,
            }),
        );
    }
    ports
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wire {
    pub from: PortRef,
    pub to: NodeId,
    /// Stable declared input key, not a socket index or display label.
    pub input: String,
}

/// An explicitly tagged experimental envelope, NOT the historical draft #14
/// v2 layout. The embedded v1 project holds all ordinary metadata, node state
/// and cluster definitions, but no top-level wires. Only this envelope's wires
/// are authoritative. The existing desktop .morph reader/writer is unchanged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortProject {
    schema_version: u32,
    format: String,
    pub project: Project,
    pub wires: Vec<Wire>,
}

struct Lowered {
    project: Project,
    adapters: BTreeMap<PortRef, NodeId>,
}

impl PortProject {
    /// Lossless migration of a validated v1 project. Cluster internals retain
    /// their original v1 layout until the cluster interface itself migrates.
    pub fn from_legacy(mut project: Project) -> Result<Self, String> {
        project.validate()?;
        let mut wires = Vec::new();
        for node in &mut project.graph.nodes {
            for (input, source) in std::mem::take(&mut node.inputs) {
                if wires.len() == MAX_WIRES {
                    return Err("port graph wire limit exceeded".into());
                }
                wires.push(Wire {
                    from: PortRef::primary(source),
                    to: node.id,
                    input,
                });
            }
        }
        let migrated = Self {
            schema_version: PORT_SCHEMA_VERSION,
            format: FORMAT.into(),
            project,
            wires,
        };
        migrated.validate()?;
        Ok(migrated)
    }

    /// Read ordinary v1 bytes or the explicitly tagged experimental envelope.
    /// Never rewrites the original bytes or treats another v2 format as ours.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_PROJECT_BYTES {
            return Err("port graph file exceeds the project byte limit".into());
        }
        #[derive(Deserialize)]
        struct Header {
            schema_version: u32,
            format: Option<String>,
        }
        let header: Header = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if header.schema_version == 1 && header.format.is_none() {
            return Self::from_legacy(persistence::decode_project(bytes)?);
        }
        if header.schema_version != PORT_SCHEMA_VERSION || header.format.as_deref() != Some(FORMAT)
        {
            return Err("unsupported port graph format or version".into());
        }
        let result: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        result.validate()?;
        Ok(result)
    }

    /// Explicit export; the normal desktop save path is deliberately unchanged.
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        self.validate()?;
        let mut bytes = BoundedBytes(Vec::new());
        serde_json::to_writer(&mut bytes, self).map_err(|e| e.to_string())?;
        Ok(bytes.0)
    }

    /// Refuse lossy downgrade. Primary-only documents can return to v1.
    pub fn to_legacy(&self) -> Result<Project, String> {
        if self.wires.iter().any(|wire| wire.from.port != PRIMARY_PORT) {
            return Err("secondary output wires cannot be represented in v1".into());
        }
        Ok(self.lower(&[])?.project)
    }

    /// Replace an input atomically. A baked input cannot be connected, and
    /// failed validation leaves the previous connection untouched.
    /// Legacy documents that already contain such wires remain readable.
    pub fn connect(&mut self, from: PortRef, to: NodeId, input: &str) -> Result<(), String> {
        let node = self.project.graph.node(to).ok_or("unknown target node")?;
        if node.baked.is_some() {
            return Err("cannot connect inputs of a baked node; unbake it first".into());
        }
        let input = node.kind.canonical_input_key(input).to_owned();
        let mut candidate = self.clone();
        candidate
            .wires
            .retain(|wire| wire.to != to || wire.input != input);
        candidate.wires.push(Wire { from, to, input });
        candidate.validate()?;
        *self = candidate;
        Ok(())
    }

    pub fn validate(&self) -> Result<(), String> {
        self.lower(&[]).map(|_| ())
    }

    /// Preserve the existing untrusted Graph API capability boundary. Both
    /// authored nodes and transient adapters must pass the same policy.
    pub fn validate_safe(&self, requested: &[PortRef]) -> Result<(), String> {
        crate::graph_api::validate_safe(&self.lower(requested)?.project.graph)
    }

    fn lower(&self, requested: &[PortRef]) -> Result<Lowered, String> {
        if self.schema_version != PORT_SCHEMA_VERSION || self.format != FORMAT {
            return Err("unsupported port graph format or version".into());
        }
        if self.wires.len() > MAX_WIRES || requested.len() > MAX_WIRES {
            return Err("port graph wire/request limit exceeded".into());
        }
        self.project.validate()?;
        if self
            .project
            .graph
            .nodes
            .iter()
            .any(|node| !node.inputs.is_empty())
        {
            return Err("ambiguous top-level wires in embedded project".into());
        }
        let kinds: BTreeMap<_, _> = self
            .project
            .graph
            .nodes
            .iter()
            .map(|node| (node.id, node.kind))
            .collect();
        let output_type = |source: PortRef| -> Result<DataType, String> {
            let kind = *kinds.get(&source.node).ok_or("unknown source node")?;
            declared_outputs(kind)
                .into_iter()
                .find(|port| port.id == source.port)
                .map(|port| port.kind)
                .ok_or_else(|| "unknown source output port".into())
        };

        let mut needed = BTreeSet::new();
        let mut targets = BTreeSet::new();
        for wire in &self.wires {
            let output = output_type(wire.from)?;
            let kind = kinds.get(&wire.to).ok_or("unknown target node")?;
            let spec = kind
                .spec()
                .inputs
                .iter()
                .find(|port| port.key == wire.input)
                .ok_or("unknown target input port")?;
            if !spec.kind.accepts(output) {
                return Err("incompatible port data types".into());
            }
            if !targets.insert((wire.to, wire.input.as_str())) {
                return Err("duplicate target input wire".into());
            }
            if wire.from.port != PRIMARY_PORT {
                needed.insert(wire.from);
            }
        }
        for &source in requested {
            output_type(source)?;
            if source.port != PRIMARY_PORT {
                needed.insert(source);
            }
        }

        let mut project = self.project.clone();
        let mut adapters = BTreeMap::new();
        // Each demanded secondary endpoint gets one shared adapter regardless
        // of fan-out. Sorted identities make allocation deterministic.
        for source in needed {
            let axis = match source.port {
                X_PORT => 0.,
                Y_PORT => 1.,
                Z_PORT => 2.,
                _ => return Err("unsupported secondary output".into()),
            };
            let id = project.graph.add(NodeKind::PointComponent, [0., 0.])?;
            let adapter = project.graph.node_mut(id).ok_or("missing adapter")?;
            adapter.preview = false;
            adapter.params.insert("axis".into(), axis);
            adapter.inputs.insert("point".into(), source.node);
            adapters.insert(source, id);
        }
        // Type checks above and full validation below allow a single graph
        // validation pass instead of Graph::connect's per-wire graph scan.
        let indices: BTreeMap<_, _> = project
            .graph
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.id, index))
            .collect();
        for wire in &self.wires {
            let source = if wire.from.port == PRIMARY_PORT {
                wire.from.node
            } else {
                *adapters.get(&wire.from).ok_or("missing output adapter")?
            };
            let index = *indices.get(&wire.to).ok_or("missing target")?;
            project.graph.nodes[index]
                .inputs
                .insert(wire.input.clone(), source);
        }
        project.validate()?;
        Ok(Lowered { project, adapters })
    }
}

struct BoundedBytes(Vec<u8>);

impl Write for BoundedBytes {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_PROJECT_BYTES.saturating_sub(self.0.len()) {
            return Err(io::Error::other("port graph exceeds project byte limit"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Results and timings refer to stable document endpoints, never adapter IDs.
#[derive(Debug, Default)]
pub struct PortEvaluation {
    pub outputs: BTreeMap<PortRef, Result<Tree, String>>,
    pub timings: BTreeMap<PortRef, NodeTiming>,
    pub computed: usize,
    pub cached: usize,
    pub cancelled: bool,
}

/// Reuse the current parallel evaluator, exact numerical revision checks,
/// cancellation and aggregate resource budget. Secondary outputs have separate
/// cache entries in the lowered graph; adapter allocation changes can cause
/// conservative cache misses. This is not yet a native multi-output kernel.
#[derive(Default)]
pub struct PortEvaluator {
    evaluator: Evaluator,
}

impl PortEvaluator {
    /// Entry point for untrusted requests; unlike the trusted library evaluator,
    /// this rejects scripts, imports, clusters and other forbidden capabilities.
    pub fn evaluate_safe(
        &mut self,
        project: &PortProject,
        requested: &[PortRef],
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<PortEvaluation, String> {
        project.validate_safe(requested)?;
        self.evaluate(project, requested, cancel)
    }

    pub fn evaluate(
        &mut self,
        project: &PortProject,
        requested: &[PortRef],
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<PortEvaluation, String> {
        let lowered = project.lower(requested)?;
        let result = self.evaluator.evaluate(&lowered.project.graph, cancel);
        let by_adapter: BTreeMap<_, _> = lowered
            .adapters
            .into_iter()
            .map(|(endpoint, id)| (id, endpoint))
            .collect();
        let endpoint = |id| {
            by_adapter
                .get(&id)
                .copied()
                .unwrap_or_else(|| PortRef::primary(id))
        };
        Ok(PortEvaluation {
            outputs: result
                .outputs
                .into_iter()
                .map(|(id, tree)| (endpoint(id), tree))
                .collect(),
            timings: result
                .node_timings
                .into_iter()
                .map(|(id, timing)| (endpoint(id), timing))
                .collect(),
            computed: result.computed,
            cached: result.cached,
            cancelled: result.cancelled,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Graph, Value};

    fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
        graph.add(kind, [0., 0.]).unwrap()
    }

    fn number(result: &PortEvaluation, source: PortRef) -> f64 {
        let tree = result.outputs[&source].as_ref().unwrap();
        let value = tree.branches.values().flatten().next().unwrap();
        value.number().unwrap()
    }

    #[test]
    fn v1_migration_round_trip_preserves_wires_and_metadata() {
        let mut graph = Graph::default();
        let source = add(&mut graph, NodeKind::Number);
        let target = add(&mut graph, NodeKind::Add);
        graph.connect(source, target, "a").unwrap();
        graph.connect(source, target, "b").unwrap();
        graph.node_mut(source).unwrap().name = "legacy slider".into();
        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("value".into(), -0.0);
        let mut legacy = Project::new("legacy", graph);
        legacy.pan = [17., -25.];
        legacy.zoom = 1.5;
        let bytes = serde_json::to_vec(&legacy).unwrap();
        let migrated = PortProject::decode(&bytes).unwrap();
        assert_eq!(migrated.wires.len(), 2);
        assert!(
            migrated
                .wires
                .iter()
                .all(|w| w.from == PortRef::primary(source))
        );
        assert!(
            migrated
                .project
                .graph
                .node(target)
                .unwrap()
                .inputs
                .is_empty()
        );
        let reopened = PortProject::decode(&migrated.encode().unwrap()).unwrap();
        let restored = reopened.to_legacy().unwrap();
        assert_eq!(legacy, restored);
        assert_eq!(
            restored.graph.node(source).unwrap().params["value"].to_bits(),
            (-0.0_f64).to_bits()
        );
    }

    #[test]
    fn point_outputs_route_independently_and_are_cached() {
        let mut graph = Graph::default();
        let point = add(&mut graph, NodeKind::Point);
        let a = add(&mut graph, NodeKind::Add);
        let b = add(&mut graph, NodeKind::Multiply);
        let c = add(&mut graph, NodeKind::Add);
        let n = graph.node_mut(point).unwrap();
        n.params.insert("x".into(), 3.);
        n.params.insert("y".into(), 7.);
        n.params.insert("z".into(), 11.);
        let mut document = PortProject::from_legacy(Project::new("point", graph)).unwrap();
        let x = PortRef {
            node: point,
            port: X_PORT,
        };
        let y = PortRef {
            node: point,
            port: Y_PORT,
        };
        let z = PortRef {
            node: point,
            port: Z_PORT,
        };
        document.connect(x, a, "a").unwrap();
        document.connect(y, b, "a").unwrap();
        document.connect(x, c, "a").unwrap();
        assert!(document.to_legacy().is_err());
        let mut document = PortProject::decode(&document.encode().unwrap()).unwrap();
        let mut evaluator = PortEvaluator::default();
        let first = evaluator.evaluate(&document, &[], &|| false).unwrap();
        assert_eq!(number(&first, x), 3.);
        assert_eq!(number(&first, y), 7.);
        assert_eq!(number(&first, PortRef::primary(a)), 13.);
        assert_eq!(number(&first, PortRef::primary(b)), 14.);
        assert_eq!(number(&first, PortRef::primary(c)), 13.);
        assert_eq!(first.outputs.len(), 6);
        assert!(!first.outputs.contains_key(&z));
        let cached = evaluator.evaluate(&document, &[], &|| false).unwrap();
        assert_eq!(cached.computed, 0);
        assert_eq!(cached.cached, 6);
        document
            .project
            .graph
            .node_mut(point)
            .unwrap()
            .params
            .insert("x".into(), 4.);
        let changed = evaluator.evaluate(&document, &[], &|| false).unwrap();
        assert_eq!(number(&changed, PortRef::primary(a)), 14.);
        assert_eq!(number(&changed, PortRef::primary(b)), 14.);
        // Y's adapter may recompute, but its unchanged numerical output keeps
        // its revision and allows its consumer to remain cached.
        assert!(changed.timings[&PortRef::primary(b)].cached);
        let demanded = evaluator.evaluate(&document, &[z], &|| false).unwrap();
        assert_eq!(number(&demanded, z), 11.);
        assert!(matches!(
            demanded.outputs[&PortRef::primary(point)]
                .as_ref()
                .unwrap()
                .branches
                .values()
                .flatten()
                .next(),
            Some(Value::Point(_))
        ));
        assert_eq!(document.project.graph.nodes.len(), 4);
    }

    #[test]
    fn invalid_rewire_is_atomic_and_cycles_are_rejected() {
        let mut graph = Graph::default();
        let point = add(&mut graph, NodeKind::Point);
        let number = add(&mut graph, NodeKind::Number);
        let add = add(&mut graph, NodeKind::Add);
        let mut document = PortProject::from_legacy(Project::new("wires", graph)).unwrap();
        document
            .connect(PortRef::primary(number), add, "a")
            .unwrap();
        let before = document.clone();
        assert!(document.connect(PortRef::primary(point), add, "a").is_err());
        assert!(
            document
                .connect(
                    PortRef {
                        node: point,
                        port: 999,
                    },
                    add,
                    "a",
                )
                .is_err()
        );
        assert!(document.connect(PortRef::primary(add), add, "a").is_err());
        assert_eq!(document, before);
        document
            .connect(
                PortRef {
                    node: point,
                    port: X_PORT,
                },
                add,
                "a",
            )
            .unwrap();
        assert!(document.connect(PortRef::primary(add), point, "x").is_err());
    }

    #[test]
    fn untrusted_port_evaluation_keeps_capability_boundary() {
        let mut graph = Graph::default();
        add(&mut graph, NodeKind::Script);
        let document = PortProject::from_legacy(Project::new("script", graph)).unwrap();
        assert!(document.validate_safe(&[]).is_err());
        assert!(
            PortEvaluator::default()
                .evaluate_safe(&document, &[], &|| false)
                .is_err()
        );
    }

    #[test]
    fn ambiguous_duplicate_and_future_documents_fail_closed() {
        let mut graph = Graph::default();
        let number = add(&mut graph, NodeKind::Number);
        let target = add(&mut graph, NodeKind::Add);
        graph.connect(number, target, "a").unwrap();
        let mut document = PortProject::from_legacy(Project::new("strict", graph)).unwrap();
        let future = document.encode().unwrap();
        let mut json: serde_json::Value = serde_json::from_slice(&future).unwrap();
        json["schema_version"] = 99.into();
        assert!(PortProject::decode(&serde_json::to_vec(&json).unwrap()).is_err());
        document.wires.push(document.wires[0].clone());
        assert!(document.validate().is_err());
        document.wires.pop();
        document
            .project
            .graph
            .node_mut(target)
            .unwrap()
            .inputs
            .insert("a".into(), number);
        assert!(document.validate().is_err());
    }
}
