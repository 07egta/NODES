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

pub mod demand;
pub mod graph;
mod legacy_copy;
pub mod list_item;
pub mod native_file;
pub mod preview;
pub mod session;

pub type PortId = u32;
pub const PRIMARY_PORT: PortId = 0;
pub const X_PORT: PortId = 1;
pub const Y_PORT: PortId = 2;
pub const Z_PORT: PortId = 3;
// Port identifiers are stable within a node kind, not globally named.
pub const DISPATCH_A_PORT: PortId = 1;
pub const DISPATCH_B_PORT: PortId = 2;
/// Stable V output for SurfaceDomain; its primary output is U.
pub const SURFACE_DOMAIN_V_PORT: PortId = 1;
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
        label: if kind == NodeKind::SurfaceDomain {
            "U Domain"
        } else {
            "Result"
        },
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
    if kind == NodeKind::SetDispatch {
        ports.extend(
            [(DISPATCH_A_PORT, "A"), (DISPATCH_B_PORT, "B")].map(|(id, label)| OutputPort {
                id,
                label,
                kind: DataType::Any,
            }),
        );
    }
    if kind == NodeKind::SurfaceDomain {
        ports.push(OutputPort {
            id: SURFACE_DOMAIN_V_PORT,
            label: "V Domain",
            kind: DataType::Number,
        });
    }
    ports
}

// Resolve by persistent identity, not declaration order or display label.
// A future duplicate declaration must never silently select the first port.
fn resolve_output(
    ports: impl IntoIterator<Item = OutputPort>,
    id: PortId,
) -> Result<OutputPort, String> {
    let mut matches = ports.into_iter().filter(|port| port.id == id);
    let output = matches.next().ok_or("unknown source output port")?;
    if matches.next().is_some() {
        return Err("ambiguous source output port ID".into());
    }
    Ok(output)
}

/// The beta can materialize XYZ of these authored tuple sources as ordinary
/// component nodes. Vectors use the same Point tuple at the current engine boundary.
pub fn is_copyable_xyz_source(kind: NodeKind) -> bool {
    matches!(kind, NodeKind::Point | NodeKind::ConstructVector)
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
    stable_adapter_ids: bool,
}

// Only transient evaluation graphs use this namespace. Saved node/wire IDs
// are never changed. Keep one spare ID so Graph::next_id can exceed all IDs.
const ADAPTER_BASE: NodeId = 1 << 63;

fn stable_adapter_id(endpoint: PortRef) -> Option<NodeId> {
    let slot = endpoint
        .node
        .checked_mul(3)?
        .checked_add(match endpoint.port {
            X_PORT => 0,
            Y_PORT => 1,
            Z_PORT => 2,
            _ => return None,
        })?;
    ADAPTER_BASE
        .checked_add(slot)
        .filter(|id| *id < NodeId::MAX)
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

    /// Read existing regular project bytes without rewriting the source file.
    pub fn load(path: &std::path::Path) -> Result<Self, String> {
        Self::decode(&persistence::read_project_bytes(path)?)
    }

    /// The read-only desktop inspector is opt-in for explicitly tagged v2.
    /// Legacy projects are not silently opened as port-graph documents.
    pub fn load_tagged(path: &std::path::Path) -> Result<Self, String> {
        Self::load_tagged_with_cancel(path, &|| false)
    }

    /// A worker can abandon tagged validation. This does not interrupt a
    /// filesystem read still blocked in the operating system.
    pub fn load_tagged_with_cancel(
        path: &std::path::Path,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        let stopped = || "作品の読み込みを停止しました。".to_owned();
        let flag = std::sync::atomic::AtomicBool::new(false);
        let stop = || PortEvaluator::latch_stop(&flag, cancel);
        if stop() {
            return Err(stopped());
        }
        let bytes = persistence::read_project_bytes(path);
        if stop() {
            return Err(stopped());
        }
        let bytes = bytes?;
        let syntax = persistence::unique_json::validate(&bytes);
        if stop() {
            return Err(stopped());
        }
        if let Err(syntax) = syntax {
            let typed = serde_json::from_slice::<Self>(&bytes).map_err(|e| e.to_string());
            return Err(persistence::unique_json::explain(syntax, typed));
        }
        let decoded = serde_json::from_slice::<Self>(&bytes);
        if stop() {
            return Err(stopped());
        }
        let result = decoded.map_err(|e| e.to_string())?;
        let lower = result.lower_with_ids(&[], false, &stop);
        if stop() {
            return Err(stopped());
        }
        lower?;
        Ok(result)
    }

    /// Read ordinary v1 bytes or the explicitly tagged experimental envelope.
    /// Never rewrites the original bytes or treats another v2 format as ours.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_PROJECT_BYTES {
            return Err("port graph file exceeds the project byte limit".into());
        }
        if let Err(syntax) = persistence::unique_json::validate(bytes) {
            return Err(persistence::unique_json::explain(
                syntax,
                Self::decode_typed(bytes),
            ));
        }
        Self::decode_typed(bytes)
    }

    /// The typed part of `decode`, after the shared syntax guard.
    fn decode_typed(bytes: &[u8]) -> Result<Self, String> {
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

    /// Explicit ordinary-editor copy, distinct from the strict `to_legacy`.
    /// Creates editable coordinate components only for actually wired outputs.
    pub fn materialize_point_ports_for_legacy_copy(&self) -> Result<Project, String> {
        let nodes: BTreeMap<_, _> = self.project.graph.nodes.iter().map(|n| (n.id, n)).collect();
        for wire in &self.wires {
            if nodes
                .get(&wire.to)
                .ok_or("unknown target node")?
                .baked
                .is_some()
            {
                return Err(
                    "固定中のノードへの配線があるため、通常版のコピーを作れません。".into(),
                );
            }
            if wire.from.port != PRIMARY_PORT {
                let node = nodes.get(&wire.from.node).ok_or("unknown source node")?;
                if !is_copyable_xyz_source(node.kind)
                    || !matches!(wire.from.port, X_PORT | Y_PORT | Z_PORT)
                {
                    return Err(
                        "点・ベクトルの X・Y・Z 以外の複数出力は通常版のコピーに変換できません。"
                            .into(),
                    );
                }
            }
        }
        // No preview requests: non-runtime lowering allocates durable graph IDs
        // and shares one adapter per connected authored endpoint.
        let Lowered {
            mut project,
            adapters,
            ..
        } = self.lower(&[])?;
        legacy_copy::place(&mut project, &adapters)?;
        project.validate()?;
        Ok(project)
    }

    /// Replace an input atomically, keeping the wire's serialized position.
    /// A baked input cannot be connected, and failed validation leaves bytes
    /// untouched. Reconnecting an identical route is not an edit.
    pub fn connect(&mut self, from: PortRef, to: NodeId, input: &str) -> Result<(), String> {
        let (input, index) = self.input_wire_slot(to, input)?;
        self.replace_input_wire_at(to, input, index, Some(from))
            .map(|_| ())
    }

    /// Compare a complete typed endpoint before an editor applies a delayed
    /// connection or disconnect. Return false for an exact no-op. The caller
    /// can keep its current Undo/Redo and dirty state in that case.
    pub fn replace_input_wire(
        &mut self,
        expected: Option<PortRef>,
        next: Option<PortRef>,
        to: NodeId,
        input: &str,
    ) -> Result<bool, String> {
        let (input, index) = self.input_wire_slot(to, input)?;
        if index.map(|i| self.wires[i].from) != expected {
            return Err("input wire changed before the edit".into());
        }
        self.replace_input_wire_at(to, input, index, next)
    }

    fn input_wire_slot(&self, to: NodeId, input: &str) -> Result<(String, Option<usize>), String> {
        let node = self.project.graph.node(to).ok_or("unknown target node")?;
        if node.baked.is_some() {
            return Err("cannot connect inputs of a baked node; unbake it first".into());
        }
        let input = node.kind.canonical_input_key(input);
        if !node.kind.spec().inputs.iter().any(|spec| spec.key == input) {
            return Err("unknown target input port".into());
        }
        let mut matches = self
            .wires
            .iter()
            .enumerate()
            .filter(|(_, wire)| wire.to == to && wire.input == input);
        let position = matches.next().map(|(index, _)| index);
        if matches.next().is_some() {
            return Err("duplicate target input wire".into());
        }
        Ok((input.to_owned(), position))
    }

    fn replace_input_wire_at(
        &mut self,
        to: NodeId,
        input: String,
        index: Option<usize>,
        next: Option<PortRef>,
    ) -> Result<bool, String> {
        if index.map(|i| self.wires[i].from) == next {
            self.validate()?;
            return Ok(false);
        }
        let mut candidate = self.clone();
        match (index, next) {
            (Some(i), Some(from)) => candidate.wires[i].from = from,
            (Some(i), None) => {
                candidate.wires.remove(i);
            }
            (None, Some(from)) => candidate.wires.push(Wire { from, to, input }),
            (None, None) => unreachable!("an absent route to itself was handled above"),
        }
        candidate.validate()?;
        self.reject_new_node_cycle(&candidate)?;
        *self = candidate;
        Ok(true)
    }

    /// The lowered evaluation graph tracks Dispatch A/B separately from the
    /// primary output, so it accepts e.g. `Dispatch.A -> ... -> side` of the
    /// same Dispatch. The native port graph (#1042) and NativePortEvaluator
    /// order work per node and reject such a document as a cycle. Refuse an
    /// edit that closes a node-level loop; a document that already holds one
    /// (saved before this check) still opens, evaluates and accepts edits.
    pub(crate) fn reject_new_node_cycle(&self, candidate: &PortProject) -> Result<(), String> {
        if graph::has_new_node_cycle(self, candidate) {
            return Err("wire would create a node-level dependency cycle".into());
        }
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
        self.lower_with_ids(requested, false, &|| false)
    }

    fn lower_with_ids(
        &self,
        requested: &[PortRef],
        runtime: bool,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Lowered, String> {
        if self.schema_version != PORT_SCHEMA_VERSION || self.format != FORMAT {
            return Err("unsupported port graph format or version".into());
        }
        if self.wires.len() > MAX_WIRES || requested.len() > MAX_WIRES {
            return Err("port graph wire/request limit exceeded".into());
        }
        self.project.validate_with_cancel(cancel)?;
        if self
            .project
            .graph
            .nodes
            .iter()
            .any(|node| !node.inputs.is_empty())
        {
            return Err("ambiguous top-level wires in embedded project".into());
        }
        let authored_nodes: BTreeMap<_, _> = self
            .project
            .graph
            .nodes
            .iter()
            .map(|node| (node.id, node))
            .collect();
        let output_type = |source: PortRef| -> Result<DataType, String> {
            let kind = authored_nodes
                .get(&source.node)
                .ok_or("unknown source node")?
                .kind;
            resolve_output(declared_outputs(kind), source.port).map(|port| port.kind)
        };

        let mut needed = BTreeSet::new();
        let mut targets = BTreeSet::new();
        for (index, wire) in self.wires.iter().enumerate() {
            if index.is_multiple_of(64) && cancel() {
                return Err("evaluation cancelled".into());
            }
            let output = output_type(wire.from)?;
            let target = authored_nodes.get(&wire.to).ok_or("unknown target node")?;
            let spec = target
                .kind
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
        for (index, &source) in requested.iter().enumerate() {
            if index.is_multiple_of(64) && cancel() {
                return Err("evaluation cancelled".into());
            }
            output_type(source)?;
            if source.port != PRIMARY_PORT {
                needed.insert(source);
            }
        }

        if cancel() {
            return Err("evaluation cancelled".into());
        }
        let mut project = self.project.clone();
        let mut adapters = BTreeMap::new();
        // A separate namespace keeps a Z wire's runtime identity unchanged
        // when someone requests (or stops requesting) an unrelated X output.
        // Do not reserve anything in the document or restrict historical IDs:
        // unusually large IDs keep the old sequential lowering instead.
        let stable_adapter_ids = runtime
            && project
                .graph
                .next_id
                .checked_add(needed.len() as NodeId)
                .is_some_and(|end| end <= ADAPTER_BASE)
            && needed
                .iter()
                .all(|&endpoint| stable_adapter_id(endpoint).is_some());
        // The embedded graph was validated above: next_id is greater than
        // every authored ID. Allocate the transient suffix once instead of
        // scanning all existing nodes in Graph::add for every endpoint.
        if needed.len() > crate::model::MAX_NODES.saturating_sub(project.graph.nodes.len()) {
            return Err(format!("ノードは {} 個までです。", crate::model::MAX_NODES));
        }
        let first_id = project.graph.next_id;
        let sequential_end = first_id
            .checked_add(needed.len() as NodeId)
            .ok_or("ノード ID をこれ以上追加できません。")?;
        let mut templates = crate::model::Graph::default();
        let point_template = templates.add(NodeKind::PointComponent, [0., 0.])?;
        let dispatch_template = templates.add(NodeKind::SetDispatch, [0., 0.])?;
        project.graph.nodes.reserve(needed.len());
        let mut highest = None::<NodeId>;
        for (offset, source) in needed.into_iter().enumerate() {
            if offset.is_multiple_of(64) && cancel() {
                return Err("evaluation cancelled".into());
            }
            let authored = *authored_nodes.get(&source.node).ok_or("missing source")?;
            let id = if stable_adapter_ids {
                stable_adapter_id(source).ok_or("missing adapter ID")?
            } else {
                first_id + offset as NodeId
            };
            highest = Some(highest.map_or(id, |other| other.max(id)));
            if authored.kind == NodeKind::SurfaceDomain {
                if source.port != SURFACE_DOMAIN_V_PORT || authored.baked.is_some() {
                    return Err("V domain cannot be recovered from a baked U output".into());
                }
                // Evaluate V from the very same surface input and matching settings,
                // not from the flattened numeric U output.
                let mut adapter = (*authored).clone();
                adapter.id = id;
                adapter.kind = NodeKind::SurfaceDomainV;
                adapter.name = NodeKind::SurfaceDomainV.spec().label.into();
                adapter.preview = false;
                adapter.inputs.clear();
                adapters.insert(source, id);
                project.graph.nodes.push(adapter);
                continue;
            }
            let (adapter_kind, setting, value) = if authored.kind == NodeKind::SetDispatch {
                if authored.baked.is_some() {
                    return Err("named Dispatch outputs cannot be recovered from one baked output; unbake the node first".into());
                }
                let side = match source.port {
                    DISPATCH_A_PORT => 0.,
                    DISPATCH_B_PORT => 1.,
                    _ => return Err("unsupported Dispatch output".into()),
                };
                (NodeKind::SetDispatch, "side", side)
            } else {
                let axis = match source.port {
                    X_PORT => 0.,
                    Y_PORT => 1.,
                    Z_PORT => 2.,
                    _ => return Err("unsupported secondary output".into()),
                };
                (NodeKind::PointComponent, "axis", axis)
            };
            let template = if adapter_kind == NodeKind::SetDispatch {
                dispatch_template
            } else {
                point_template
            };
            let mut adapter = templates.node(template).ok_or("missing adapter")?.clone();
            adapter.id = id;
            adapter.preview = false;
            adapter.params.insert(setting.into(), value);
            if adapter_kind == NodeKind::SetDispatch {
                adapter.off = authored.off;
                // Named A/B are two views of the same authored inputs. Copy
                // only their evaluation settings, not the primary side
                // selector or its transform (nor display-only wire metadata).
                for input in ["list", "pattern"] {
                    let key = format!("{}{input}", crate::data_tree::PORT_PREFIX);
                    if let Some(&mode) = authored.params.get(&key) {
                        adapter.params.insert(key, mode);
                    }
                }
            } else {
                adapter.inputs.insert("point".into(), source.node);
            }
            adapters.insert(source, id);
            project.graph.nodes.push(adapter);
        }
        if stable_adapter_ids && let Some(id) = highest {
            project.graph.next_id = id + 1;
        } else {
            project.graph.next_id = sequential_end;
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
        for (index, wire) in self.wires.iter().enumerate() {
            if index.is_multiple_of(64) && cancel() {
                return Err("evaluation cancelled".into());
            }
            let source = if wire.from.port == PRIMARY_PORT {
                wire.from.node
            } else {
                *adapters.get(&wire.from).ok_or("missing output adapter")?
            };
            let index = *indices.get(&wire.to).ok_or("missing target")?;
            project.graph.nodes[index]
                .inputs
                .insert(wire.input.clone(), source);
            if project.graph.nodes[index].kind == NodeKind::SurfaceDomain
                && wire.input == "surface"
                && let Some(id) = adapters.get(&PortRef {
                    node: wire.to,
                    port: SURFACE_DOMAIN_V_PORT,
                })
            {
                let i = *indices.get(id).ok_or("missing V domain adapter")?;
                project.graph.nodes[i]
                    .inputs
                    .insert(wire.input.clone(), source);
            }
            // A and B consume the same list/pattern trees, but explicitly
            // disregard the legacy primary output's chosen side or side wire.
            if project.graph.nodes[index].kind == NodeKind::SetDispatch
                && matches!(wire.input.as_str(), "list" | "pattern")
            {
                for port in [DISPATCH_A_PORT, DISPATCH_B_PORT] {
                    if let Some(id) = adapters.get(&PortRef {
                        node: wire.to,
                        port,
                    }) {
                        let i = *indices.get(id).ok_or("missing Dispatch adapter")?;
                        project.graph.nodes[i]
                            .inputs
                            .insert(wire.input.clone(), source);
                    }
                }
            }
        }
        project.validate_with_cancel(cancel)?;
        Ok(Lowered {
            project,
            adapters,
            stable_adapter_ids,
        })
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
/// cache entries in the lowered graph; ordinary IDs keep a stable transient
/// adapter namespace. This is not yet a native multi-output kernel.
#[derive(Default)]
pub struct PortEvaluator {
    evaluator: Evaluator,
    stable_adapter_ids: Option<bool>,
    max_threads: Option<usize>,
}

impl PortEvaluator {
    /// Limit the existing engine's worker lanes (1 = serial). This is a cap,
    /// not a guarantee that a particular graph will use that many workers.
    pub fn set_max_threads(&mut self, threads: usize) {
        self.max_threads = Some(threads);
        self.evaluator.set_max_threads(threads);
    }

    /// Discard all results when changing document or kernel context, keeping
    /// the caller's worker cap. This never modifies the authored graph.
    pub fn clear_cache(&mut self) {
        self.evaluator = Evaluator::default();
        if let Some(threads) = self.max_threads {
            self.evaluator.set_max_threads(threads);
        }
        self.stable_adapter_ids = None;
    }

    /// Entry point for untrusted requests; unlike the trusted library evaluator,
    /// this rejects scripts, imports, clusters and other forbidden capabilities.
    pub fn evaluate_safe(
        &mut self,
        project: &PortProject,
        requested: &[PortRef],
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<PortEvaluation, String> {
        let latched = std::sync::atomic::AtomicBool::new(false);
        let stop = || Self::latch_stop(&latched, cancel);
        if stop() {
            return Ok(Self::cancelled_before_evaluation());
        }
        let lowered = project.lower_with_ids(requested, true, &stop);
        if stop() {
            return Ok(Self::cancelled_before_evaluation());
        }
        let lowered = lowered?;
        let valid = crate::graph_api::validate_safe_with_cancel(&lowered.project.graph, &stop);
        if stop() {
            return Ok(Self::cancelled_before_evaluation());
        }
        valid?;
        Ok(self.evaluate_lowered(lowered, &stop))
    }

    /// Read-only preview worker entry. Installs an owned native watcher on
    /// this thread, including its synchronous STEP validation. It does not
    /// imply that thread-local observers follow unrelated evaluator lanes.
    pub fn evaluate_preview(
        &mut self,
        project: &PortProject,
        requested: &[PortRef],
        watch: std::sync::Arc<dyn solidcraft_kernel::watch::Watch>,
    ) -> Result<PortEvaluation, String> {
        let stop = || watch.cancelled();
        solidcraft_kernel::watch::watching(watch.clone(), || {
            self.evaluate_safe(project, requested, &stop)
        })
    }

    pub fn evaluate(
        &mut self,
        project: &PortProject,
        requested: &[PortRef],
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<PortEvaluation, String> {
        let latched = std::sync::atomic::AtomicBool::new(false);
        let stop = || Self::latch_stop(&latched, cancel);
        if stop() {
            return Ok(Self::cancelled_before_evaluation());
        }
        let lowered = project.lower_with_ids(requested, true, &stop);
        if stop() {
            return Ok(Self::cancelled_before_evaluation());
        }
        Ok(self.evaluate_lowered(lowered?, &stop))
    }

    fn latch_stop(flag: &std::sync::atomic::AtomicBool, cancel: &dyn Fn() -> bool) -> bool {
        use std::sync::atomic::Ordering;
        if flag.load(Ordering::Acquire) {
            return true;
        }
        if cancel() {
            flag.store(true, Ordering::Release);
        }
        flag.load(Ordering::Acquire)
    }

    fn cancelled_before_evaluation() -> PortEvaluation {
        PortEvaluation {
            cancelled: true,
            ..PortEvaluation::default()
        }
    }

    fn evaluate_lowered(
        &mut self,
        lowered: Lowered,
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> PortEvaluation {
        if self
            .stable_adapter_ids
            .is_some_and(|old| old != lowered.stable_adapter_ids)
        {
            // Neither authored IDs nor sequential adapters may reuse cache
            // entries left by a different namespace after file/ID changes.
            self.clear_cache();
        }
        self.stable_adapter_ids = Some(lowered.stable_adapter_ids);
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
        PortEvaluation {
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
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Graph, Value};

    #[test]
    fn output_lookup_rejects_duplicate_id_in_either_order() {
        let first = OutputPort {
            id: 1,
            label: "X",
            kind: DataType::Number,
        };
        let duplicate = OutputPort {
            id: 1,
            label: "different",
            kind: DataType::Any,
        };
        for ports in [[first, duplicate], [duplicate, first]] {
            assert_eq!(
                resolve_output(ports, 1).unwrap_err(),
                "ambiguous source output port ID"
            );
            assert_eq!(
                resolve_output(ports, 99).unwrap_err(),
                "unknown source output port"
            );
        }
        let second = OutputPort { id: 2, ..first };
        assert_eq!(resolve_output([second, first], 1).unwrap(), first);
        assert_eq!(resolve_output([first, second], 2).unwrap(), second);
    }

    fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
        graph.add(kind, [0., 0.]).unwrap()
    }

    fn number(result: &PortEvaluation, source: PortRef) -> f64 {
        let tree = result.outputs[&source].as_ref().unwrap();
        let value = tree.branches.values().flatten().next().unwrap();
        value.number().unwrap()
    }

    #[test]
    fn tagged_file_reader_bounds_plain_and_stopped_inputs_before_visibility() {
        use std::{
            fs,
            path::PathBuf,
            sync::atomic::{AtomicUsize, Ordering},
        };
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = format!(
            "{stamp}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let dir = Scratch(std::env::temp_dir().join(format!(
            "nodes-tagged-boundary-{}-{stamp}",
            std::process::id()
        )));
        fs::create_dir(&dir.0).unwrap();
        let marked = dir.0.join("tagged.morph");
        let doc = PortProject::from_legacy(Project::new("tagged", Graph::default())).unwrap();
        let bytes = doc.encode().unwrap();
        let mut padded = bytes.clone();
        padded.resize(MAX_PROJECT_BYTES, b' ');
        fs::write(&marked, &padded).unwrap();
        assert_eq!(PortProject::load_tagged(&marked).unwrap(), doc);
        assert_eq!(fs::read(&marked).unwrap(), padded);
        padded.push(b' ');
        fs::write(&marked, &padded).unwrap();
        assert!(
            PortProject::load_tagged(&marked)
                .unwrap_err()
                .contains("8 MB")
        );
        assert_eq!(fs::read(&marked).unwrap(), padded);
        let v1 = dir.0.join("ordinary.morph");
        persistence::save(&v1, &Project::new("ordinary", Graph::default())).unwrap();
        assert!(PortProject::load(&v1).is_ok());
        assert!(PortProject::load_tagged(&v1).is_err());
        fs::write(&marked, b"{").unwrap();
        let miss = dir.0.join("never-created.morph");
        for (p, n) in [(&miss, 2), (&marked, 3)] {
            assert!(!PortProject::load_tagged(p).unwrap_err().contains("停止"));
            let calls = AtomicUsize::new(0);
            let e = PortProject::load_tagged_with_cancel(p, &|| {
                calls.fetch_add(1, Ordering::Relaxed) + 1 == n
            })
            .unwrap_err();
            assert_eq!(e, "作品の読み込みを停止しました。");
        }
        assert_eq!(fs::read(&marked).unwrap(), b"{");
        assert!(!miss.exists());
    }

    #[test]
    fn preview_can_stop_after_actual_step_entity_progress() {
        use solidcraft_kernel::watch;
        use std::sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        };
        #[derive(Default)]
        struct Trace {
            stop: AtomicBool,
            stages: Mutex<Vec<(&'static str, usize, usize)>>,
        }
        impl watch::Watch for Trace {
            fn cancelled(&self) -> bool {
                self.stop.load(Ordering::Acquire)
            }
            fn progress(&self, stage: &'static str, done: usize, total: usize) {
                let mut log = self.stages.lock().unwrap();
                log.push((stage, done, total));
                if log
                    .iter()
                    .filter(|(phase, _, _)| *phase == "reading")
                    .count()
                    == 2
                {
                    self.stop.store(true, Ordering::Release);
                }
            }
        }
        let never = || false;
        let b = crate::kernel_bridge::box_solid(2., 3., 4., &never).unwrap();
        let mut step = crate::kernel_bridge::step_export(&[&b], &never).unwrap();
        let pos = step.rfind("ENDSEC;").unwrap();
        let mut extra = String::new();
        for i in 400_000..408_320 {
            use std::fmt::Write;
            writeln!(extra, "#{i}=CARTESIAN_POINT('',(0.,0.,0.));").unwrap();
        }
        step.insert_str(pos, &extra);
        assert!(step.len() < crate::baked::MAX_BAKED_BYTES);
        let mut graph = Graph::default();
        let box_id = add(&mut graph, NodeKind::ExactBox);
        let p = add(&mut graph, NodeKind::Point);
        let add_id = add(&mut graph, NodeKind::Add);
        graph.node_mut(p).unwrap().params.insert("z".into(), 19.);
        graph
            .node_mut(add_id)
            .unwrap()
            .params
            .insert("b".into(), 100.);
        graph.node_mut(box_id).unwrap().baked = Some(crate::model::Baked {
            inputs: Default::default(),
            data:
                serde_json::json!({"branches":[{"path":[0],"items":[{"type":"brep","step":step}]}]})
                    .into(),
        });
        let z = PortRef { node: p, port: 3 };
        let mut doc = PortProject::from_legacy(Project::new("preview stop", graph)).unwrap();
        doc.connect(z, add_id, "a").unwrap();
        let before = doc.encode().unwrap();
        let w = Arc::new(Trace::default());
        let mut e = PortEvaluator::default();
        let requested = [z, PortRef::primary(box_id), PortRef::primary(add_id)];
        let out = e.evaluate_preview(&doc, &requested, w.clone()).unwrap();
        assert!(out.cancelled && out.outputs.is_empty() && out.timings.is_empty());
        assert!(watch::current().is_none());
        let trace = w.stages.lock().unwrap();
        assert_eq!(trace.len(), 2, "{trace:?}");
        assert!(
            trace
                .iter()
                .all(|(name, d, t)| *name == "reading" && *d > 0 && *d < *t)
        );
        assert!(trace[1].1 > trace[0].1);
        assert_eq!(doc.encode().unwrap(), before);
        let resumed = e.evaluate_safe(&doc, &requested, &never).unwrap();
        assert!(!resumed.cancelled);
        assert_eq!(number(&resumed, z), 19.);
        assert_eq!(number(&resumed, PortRef::primary(add_id)), 119.);
        let g = resumed.outputs[&PortRef::primary(box_id)]
            .as_ref()
            .unwrap()
            .branches
            .values()
            .flatten()
            .next()
            .unwrap();
        assert!(matches!(g,Value::Brep(body) if (body.volume().unwrap()-24.).abs()<1e-9));
    }

    #[test]
    fn one_shot_stop_survives_mid_surface_validation() {
        use crate::surface_kernel::{Surface, SurfaceValue};
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let mut graph = Graph::default();
        let id = add(&mut graph, NodeKind::SphereSurface);
        let tree = Tree::single(Value::Surface(Arc::new(
            SurfaceValue::new(Surface::sphere(2.).unwrap(), &|| false).unwrap(),
        )));
        graph.bake_node(id, &tree).unwrap();
        let key = PortRef::primary(id);
        let doc = PortProject::from_legacy(Project::new("surface", graph)).unwrap();
        let before = doc.encode().unwrap();
        let mut e = PortEvaluator::default();
        for trusted in [true, false] {
            let called = AtomicUsize::new(0);
            let stop = || called.fetch_add(1, Ordering::Relaxed) + 1 == 7;
            let out = if trusted {
                e.evaluate(&doc, &[key], &stop)
            } else {
                e.evaluate_safe(&doc, &[key], &stop)
            }
            .unwrap();
            assert!(out.cancelled && out.outputs.is_empty() && out.timings.is_empty());
            assert_eq!(called.load(Ordering::Relaxed), 7);
        }
        assert_eq!(
            e.evaluate_safe(&doc, &[key], &|| false).unwrap().outputs[&key],
            Ok(tree)
        );
        assert_eq!(doc.encode().unwrap(), before);
    }

    #[test]
    fn cancelled_port_preview_does_not_decode_invalid_baked_geometry() {
        let mut graph = Graph::default();
        let point = add(&mut graph, NodeKind::Point);
        graph
            .node_mut(point)
            .unwrap()
            .params
            .insert("z".into(), 19.);
        let z = PortRef {
            node: point,
            port: 3,
        };
        let mut p = PortProject::from_legacy(Project::new("stop", graph)).unwrap();
        let mut e = PortEvaluator::default();
        let run = e.evaluate_safe(&p, &[z], &|| false).unwrap();
        assert_eq!(number(&run, z), 19.);
        p.project.graph.node_mut(point).unwrap().baked = Some(crate::model::Baked {
            inputs: Default::default(),
            data: serde_json::json!({"branches":[{"path":[0],"items":[{"type":"brep","step":"invalid"}]}]}).into(),
        });
        for trusted in [true, false] {
            let calls = std::sync::atomic::AtomicUsize::new(0);
            let stop = || {
                calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                true
            };
            let r = if trusted {
                e.evaluate(&p, &[z], &stop)
            } else {
                e.evaluate_safe(&p, &[z], &stop)
            }
            .unwrap();
            assert!(r.cancelled && r.outputs.is_empty() && r.timings.is_empty());
            assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 1);
        }
        assert!(
            e.evaluate_safe(&p, &[z], &|| false).is_err(),
            "live validation must still reject the malformed snapshot"
        );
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
    fn tagged_historical_cycle_does_not_authorize_another_component_cycle() {
        let mut graph = Graph::default();
        let older = add(&mut graph, NodeKind::SetDispatch);
        let unrelated = add(&mut graph, NodeKind::SetDispatch);
        let sink = add(&mut graph, NodeKind::Reroute);
        let first_a = PortRef {
            node: older,
            port: DISPATCH_A_PORT,
        };
        let other_a = PortRef {
            node: unrelated,
            port: DISPATCH_A_PORT,
        };
        let mut clean = PortProject::from_legacy(Project::new("older typed file", graph)).unwrap();
        assert!(
            clean
                .connect(other_a, unrelated, "side")
                .unwrap_err()
                .contains("node-level dependency cycle")
        );

        // Older tagged files allowed a loop visible to the one-node order,
        // but not to the port-lowered evaluator: Dispatch.A ignores side.
        clean.wires.push(Wire {
            from: first_a,
            to: older,
            input: "side".into(),
        });
        let bytes = clean.encode().unwrap();
        let mut opened = PortProject::decode(&bytes).unwrap();
        assert_eq!(opened.encode().unwrap(), bytes);
        assert!(graph::has_node_cycle(&opened));
        let result = opened.connect(other_a, unrelated, "side");
        assert!(
            result.is_err(),
            "an existing historical cycle authorized a second component cycle"
        );
        assert_eq!(opened.encode().unwrap(), bytes);

        opened.connect(other_a, sink, "value").unwrap();
        let saved = opened.encode().unwrap();
        let reopened = PortProject::decode(&saved).unwrap();
        assert_eq!(reopened.wires[0], clean.wires[0]);
        assert_eq!(reopened.wires[1].from, other_a);
        assert_eq!(reopened.wires[1].to, sink);
    }

    #[test]
    fn tagged_historical_cycle_detects_a_new_named_remote_cycle() {
        let mut graph = Graph::default();
        let old = add(&mut graph, NodeKind::SetDispatch);
        let dispatch = add(&mut graph, NodeKind::SetDispatch);
        let send = add(&mut graph, NodeKind::RemoteSend);
        let receive = add(&mut graph, NodeKind::RemoteReceive);
        graph.node_mut(send).unwrap().script = "Cycle channel".into();
        graph.node_mut(receive).unwrap().script = "Cycle channel".into();
        let a = |node| PortRef {
            node,
            port: DISPATCH_A_PORT,
        };
        let mut project =
            PortProject::from_legacy(Project::new("historical remote", graph)).unwrap();
        project.wires.push(Wire {
            from: a(old),
            to: old,
            input: "side".into(),
        });
        project
            .connect(PortRef::primary(receive), dispatch, "side")
            .unwrap();
        let bytes = project.encode().unwrap();
        let mut opened = PortProject::decode(&bytes).unwrap();
        let result = opened.connect(a(dispatch), send, crate::remote_nodes::VALUE_KEY);
        assert!(
            result.is_err(),
            "a newly populated named sender closed a second component cycle"
        );
        assert!(result.unwrap_err().contains("node-level dependency cycle"));
        assert_eq!(opened.encode().unwrap(), bytes);

        // An unbound receiver does not create a phantom sender dependency.
        opened.project.graph.node_mut(receive).unwrap().script = "unbound".into();
        opened
            .connect(a(dispatch), send, crate::remote_nodes::VALUE_KEY)
            .unwrap();
        assert_eq!(
            PortProject::decode(&opened.encode().unwrap()).unwrap(),
            opened
        );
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

#[cfg(test)]
mod stable_adapter_tests {
    use super::*;
    use crate::model::{Graph, Value};

    fn model(source_id: Option<NodeId>) -> (PortProject, PortRef, PortRef, PortRef) {
        let mut graph = Graph::default();
        if let Some(id) = source_id {
            graph.next_id = id;
        }
        let source = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let add = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        for (k, v) in [("x", 2.), ("y", 7.), ("z", 19.)] {
            graph.node_mut(source).unwrap().params.insert(k.into(), v);
        }
        graph.node_mut(add).unwrap().params.insert("b".into(), 100.);
        let x = PortRef {
            node: source,
            port: X_PORT,
        };
        let z = PortRef {
            node: source,
            port: Z_PORT,
        };
        let mut doc = PortProject::from_legacy(Project::new("axes", graph)).unwrap();
        doc.connect(z, add, "a").unwrap();
        (doc, x, z, PortRef::primary(add))
    }

    fn value(eval: &PortEvaluation, endpoint: PortRef) -> f64 {
        let item = eval.outputs[&endpoint]
            .as_ref()
            .unwrap()
            .branches
            .values()
            .flatten()
            .next()
            .unwrap();
        let Value::Number(value) = item else {
            panic!("expected numeric output");
        };
        *value
    }

    #[test]
    fn adding_and_releasing_a_requested_x_does_not_invalidate_a_saved_z_consumer() {
        let (original, x, z, total) = model(None);
        let bytes = original.encode().unwrap();
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("nodes-port-cache-{}-{nonce}", std::process::id()));
        let mut f = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)
            .unwrap();
        struct Scratch(std::path::PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let path = Scratch(path);
        f.write_all(&bytes).unwrap();
        drop(f);
        let doc = PortProject::decode(&std::fs::read(&path.0).unwrap()).unwrap();
        let mut evaluator = PortEvaluator::default();
        let warm = evaluator.evaluate_safe(&doc, &[], &|| false).unwrap();
        assert_eq!((value(&warm, z), value(&warm, total)), (19., 119.));
        assert!(!warm.outputs.contains_key(&x));
        let show = evaluator.evaluate_safe(&doc, &[x], &|| false).unwrap();
        assert_eq!(
            (value(&show, x), value(&show, z), value(&show, total)),
            (2., 19., 119.)
        );
        assert!(show.timings[&total].cached);
        assert!(show.timings[&z].cached);
        let hide = evaluator.evaluate_safe(&doc, &[], &|| false).unwrap();
        assert_eq!(value(&hide, total), 119.);
        assert!(hide.timings[&total].cached);
        assert!(!hide.outputs.contains_key(&x));
        assert_eq!(doc.encode().unwrap(), bytes);
        assert_eq!(std::fs::read(&path.0).unwrap(), bytes);
    }

    #[test]
    fn a_requested_axis_does_not_recompute_any_of_256_consumers_of_another_axis() {
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        graph.node_mut(point).unwrap().params.insert("x".into(), 2.);
        graph
            .node_mut(point)
            .unwrap()
            .params
            .insert("z".into(), 19.);
        let ids: Vec<_> = (0..256)
            .map(|i| {
                let node = graph.add(NodeKind::Add, [0.; 2]).unwrap();
                graph
                    .node_mut(node)
                    .unwrap()
                    .params
                    .insert("b".into(), f64::from(i));
                node
            })
            .collect();
        let x = PortRef {
            node: point,
            port: X_PORT,
        };
        let z = PortRef {
            node: point,
            port: Z_PORT,
        };
        let mut doc = PortProject::from_legacy(Project::new("fan-out", graph)).unwrap();
        doc.wires = ids
            .iter()
            .map(|&id| Wire {
                from: z,
                to: id,
                input: "a".into(),
            })
            .collect();
        let doc = PortProject::decode(&doc.encode().unwrap()).unwrap();
        let mut e = PortEvaluator::default();
        let warm = e.evaluate_safe(&doc, &[], &|| false).unwrap();
        assert_eq!(warm.computed, 258);
        let visible = e.evaluate_safe(&doc, &[x], &|| false).unwrap();
        assert_eq!(value(&visible, x), 2.);
        assert_eq!(value(&visible, z), 19.);
        assert_eq!((visible.computed, visible.cached), (1, 258));
        for (i, id) in ids.into_iter().enumerate() {
            let endpoint = PortRef::primary(id);
            assert_eq!(value(&visible, endpoint), 19. + i as f64);
            assert!(visible.timings[&endpoint].cached);
        }
    }

    #[test]
    fn high_authored_ids_use_legacy_lowering_without_cross_namespace_cache_aliases() {
        let (normal, x, _, total) = model(None);
        let (high, hx, hz, ht) = model(Some(ADAPTER_BASE + 1));
        let mut e = PortEvaluator::default();
        assert_eq!(
            value(&e.evaluate(&normal, &[x], &|| false).unwrap(), total),
            119.
        );
        let round = PortProject::decode(&high.encode().unwrap()).unwrap();
        let r = e.evaluate_safe(&round, &[hx], &|| false).unwrap();
        assert_eq!(
            (value(&r, hx), value(&r, hz), value(&r, ht)),
            (2., 19., 119.)
        );
        assert_eq!(e.stable_adapter_ids, Some(false));
        let mut changed = normal;
        changed
            .project
            .graph
            .node_mut(x.node)
            .unwrap()
            .params
            .insert("z".into(), 8.);
        let r = e.evaluate(&changed, &[x], &|| false).unwrap();
        assert_eq!(value(&r, total), 108.);
        assert!(!r.timings[&total].cached);
    }
}
