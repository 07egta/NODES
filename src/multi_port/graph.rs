//! Native, evaluator-independent top-level connection model.
//!
//! The legacy Graph is retained as node/annotation/cluster metadata, with its
//! top-level Node::inputs empty. Only the ordered Wire list owns live edges.
//! No evaluation adapters, serialization changes or shadow NodeId edges.
use super::{
    FORMAT, MAX_WIRES, OutputPort, PORT_SCHEMA_VERSION, PRIMARY_PORT, PortProject, PortRef, Wire,
    declared_outputs,
};
use crate::model::{DataType, Graph, InputSpec, Node, NodeId, NodeKind, Tree};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Additional declared outputs, keyed by authored node ID. Built-in output
/// IDs and types cannot be replaced. Labels are static like NodeSpec labels.
pub type ExtraOutputs = BTreeMap<NodeId, Vec<OutputPort>>;

/// Successful output data keyed by the complete endpoint, not a node or slot.
/// Missing entries are not equivalent to a present empty tree. Evaluation state,
/// errors, revision ownership and resource accounting belong to the evaluator.
pub type PortTrees = BTreeMap<PortRef, Tree>;
pub const MAX_EXTRA_OUTPUTS: usize = 65_536;
/// Maximum number of live top-level wires, shared with the staged graph.
pub const MAX_PORT_WIRES: usize = MAX_WIRES;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortGraphError {
    InvalidLegacy(String),
    InvalidTaggedFormat,
    EmbeddedWires,
    WireLimit,
    OutputLimit,
    UnknownNode(NodeId),
    UnknownInput {
        node: NodeId,
        key: String,
    },
    UnknownOutput(PortRef),
    DuplicateOutput(PortRef),
    StaleOutputs,
    OutputRemoval(PortRef),
    OutputTypeChanged(PortRef),
    OutputValueTypeMismatch {
        source: PortRef,
        actual: DataType,
        expected: DataType,
    },
    BakedTarget(NodeId),
    BakedOutput(PortRef),
    TypeMismatch {
        source: PortRef,
        actual: DataType,
        expected: DataType,
    },
    DuplicateWire(Wire),
    Cycle,
    StaleInput,
    DuplicateInputEdit {
        node: NodeId,
        key: String,
    },
    EditLimit,
    MissingWire,
    NotLegacyRepresentable,
}

impl fmt::Display for PortGraphError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for PortGraphError {}

/// Lossless handoff to future editor/evaluator/codec owners. Top-level
/// metadata must contain no live legacy inputs. Cluster internals and baked
/// restoration records intentionally retain their historical representation.
#[derive(Clone, Debug, PartialEq)]
pub struct PortGraphParts {
    pub metadata: Graph,
    pub wires: Vec<Wire>,
    pub extra_outputs: ExtraOutputs,
}

/// One compare-and-replace operation within an atomic connection edit.
#[derive(Clone, Copy, Debug)]
pub struct InputReplacement<'a> {
    pub to: NodeId,
    pub input: &'a str,
    pub expected: &'a [PortRef],
    pub next: &'a [PortRef],
}

/// Maximum number of distinct input replacements in a single transaction.
pub const MAX_INPUT_EDITS: usize = MAX_WIRES;

/// Read-only, borrowed index for querying many connections in one snapshot.
/// It cannot outlive or be used across a mutable graph edit. The wire list
/// remains the only authority; building this index never changes the graph.
pub struct PortGraphIndex<'a> {
    nodes: BTreeMap<NodeId, &'a Node>,
    incoming: BTreeMap<NodeId, BTreeMap<&'a str, Vec<PortRef>>>,
    outgoing: BTreeMap<PortRef, Vec<&'a Wire>>,
}

impl<'a> PortGraphIndex<'a> {
    /// Authored metadata by stable node ID, without scanning the node list.
    pub fn node(&self, id: NodeId) -> Option<&'a Node> {
        self.nodes.get(&id).copied()
    }

    /// Ordered sources of a declared input, accepting canonical aliases.
    pub fn incoming(&self, to: NodeId, input: &str) -> Result<&[PortRef], PortGraphError> {
        let node = self.node(to).ok_or(PortGraphError::UnknownNode(to))?;
        let key = canonical_input_for_node(node, input)?;
        Ok(self
            .incoming
            .get(&to)
            .and_then(|inputs| inputs.get(key))
            .map_or(&[], Vec::as_slice))
    }

    /// Downstream wires in authored order, including all fan-in positions.
    pub fn outgoing(&self, source: PortRef) -> &[&'a Wire] {
        self.outgoing.get(&source).map_or(&[], Vec::as_slice)
    }
}

/// Validated graph with stable output identities and ordered fan-in.
/// This type does not implement Serialize; consumers must opt into migration.
/// No mutable reference to the authoritative edge list is exposed.
#[derive(Clone, Debug, PartialEq)]
pub struct PortGraph {
    parts: PortGraphParts,
}

impl Graph {
    /// Consume an ordinary graph and migrate its live edges without changing IDs.
    pub fn into_port_graph(self) -> Result<PortGraph, PortGraphError> {
        PortGraph::from_legacy(self)
    }
}

impl TryFrom<&PortProject> for PortGraph {
    type Error = PortGraphError;

    /// Import exact endpoint IDs and wire order from the supported tagged format.
    /// This validates the native graph, not project-level data or adapter lowering.
    fn try_from(project: &PortProject) -> Result<Self, Self::Error> {
        if project.schema_version != PORT_SCHEMA_VERSION || project.format != FORMAT {
            return Err(PortGraphError::InvalidTaggedFormat);
        }
        if project.wires.len() > MAX_WIRES {
            return Err(PortGraphError::WireLimit);
        }
        Self::from_parts(PortGraphParts {
            metadata: project.project.graph.clone(),
            wires: project.wires.clone(),
            extra_outputs: ExtraOutputs::new(),
        })
    }
}

impl PortGraph {
    pub fn from_legacy(mut graph: Graph) -> Result<Self, PortGraphError> {
        graph.validate().map_err(PortGraphError::InvalidLegacy)?;
        let mut wires = Vec::new();
        for node in &mut graph.nodes {
            for (input, source) in std::mem::take(&mut node.inputs) {
                if wires.len() == MAX_WIRES {
                    return Err(PortGraphError::WireLimit);
                }
                wires.push(Wire {
                    from: PortRef::primary(source),
                    to: node.id,
                    input,
                });
            }
        }
        Self::from_parts(PortGraphParts {
            metadata: graph,
            wires,
            extra_outputs: ExtraOutputs::new(),
        })
    }

    pub fn from_parts(parts: PortGraphParts) -> Result<Self, PortGraphError> {
        if parts.wires.len() > MAX_WIRES {
            return Err(PortGraphError::WireLimit);
        }
        if parts.metadata.nodes.iter().any(|n| !n.inputs.is_empty()) {
            return Err(PortGraphError::EmbeddedWires);
        }
        parts
            .metadata
            .validate()
            .map_err(PortGraphError::InvalidLegacy)?;
        connection_order(&parts.metadata, &parts.wires, &parts.extra_outputs)?;
        Ok(Self { parts })
    }

    pub fn into_parts(self) -> PortGraphParts {
        self.parts
    }

    /// Node state only. Do not evaluate or save this as a connected legacy graph.
    pub fn metadata(&self) -> &Graph {
        &self.parts.metadata
    }

    pub fn wires(&self) -> &[Wire] {
        &self.parts.wires
    }

    pub fn extra_outputs(&self) -> &ExtraOutputs {
        &self.parts.extra_outputs
    }

    /// Allocate an authored node using the existing ID allocator and defaults.
    /// The native wire list remains authoritative. Validation is atomic.
    pub fn add_node(
        &mut self,
        kind: NodeKind,
        position: [f32; 2],
    ) -> Result<NodeId, PortGraphError> {
        let mut candidate = self.parts.clone();
        let id = candidate
            .metadata
            .add(kind, position)
            .map_err(PortGraphError::InvalidLegacy)?;
        *self = Self::from_parts(candidate)?;
        Ok(id)
    }

    /// Remove authored nodes and their incident native edges/declarations.
    /// Retain the existing allocator, prune group membership and baked
    /// restoration links, and reject a newly activated remote cycle atomically.
    pub fn remove_nodes(&mut self, ids: &BTreeSet<NodeId>) -> Result<bool, PortGraphError> {
        if ids.is_empty() {
            return Ok(false);
        }
        let existing: BTreeSet<_> = self.metadata().nodes.iter().map(|node| node.id).collect();
        if let Some(&id) = ids.difference(&existing).next() {
            return Err(PortGraphError::UnknownNode(id));
        }
        let mut candidate = self.parts.clone();
        candidate
            .metadata
            .remove_nodes_checked(ids)
            .map_err(PortGraphError::InvalidLegacy)?;
        crate::annotations::prune(&mut candidate.metadata);
        candidate
            .wires
            .retain(|wire| !ids.contains(&wire.from.node) && !ids.contains(&wire.to));
        candidate.extra_outputs.retain(|id, _| !ids.contains(id));
        *self = Self::from_parts(candidate)?;
        Ok(true)
    }

    /// Rename one remote endpoint without activating an invalid hidden edge.
    /// The existing remote-name rules are reused; validation then includes
    /// every native fan-in source rather than only the legacy metadata graph.
    pub fn set_remote_channel(
        &mut self,
        node: NodeId,
        channel: &str,
    ) -> Result<bool, PortGraphError> {
        let current = self
            .metadata()
            .node(node)
            .ok_or(PortGraphError::UnknownNode(node))?;
        if crate::remote_nodes::is_kind(current.kind) && current.script == channel {
            return Ok(false);
        }
        let mut candidate = self.parts.clone();
        crate::remote_nodes::set_channel(&mut candidate.metadata, node, channel)
            .map_err(PortGraphError::InvalidLegacy)?;
        *self = Self::from_parts(candidate)?;
        Ok(true)
    }

    /// Built-ins first, then explicitly declared additional outputs in order.
    /// An output's ID, not its position or label, is its identity.
    pub fn outputs(&self, node: NodeId) -> Result<Vec<OutputPort>, PortGraphError> {
        let node = self
            .metadata()
            .node(node)
            .ok_or(PortGraphError::UnknownNode(node))?;
        let mut ports = declared_outputs(node.kind);
        if let Some(extra) = self.parts.extra_outputs.get(&node.id) {
            ports.extend_from_slice(extra);
        }
        Ok(ports)
    }

    /// Declared type of one stable output, regardless of connection count.
    pub fn output_type(&self, source: PortRef) -> Result<DataType, PortGraphError> {
        self.outputs(source.node)?
            .into_iter()
            .find(|port| port.id == source.port)
            .map(|port| port.kind)
            .ok_or(PortGraphError::UnknownOutput(source))
    }

    /// Resolve a receiving input to its existing canonical key and declared
    /// type. The identity is (node ID, spec.key), never the display label.
    pub fn input_spec(
        &self,
        to: NodeId,
        input: &str,
    ) -> Result<&'static InputSpec, PortGraphError> {
        let node = self
            .metadata()
            .node(to)
            .ok_or(PortGraphError::UnknownNode(to))?;
        input_spec_for_node(node, input)
    }

    /// Check one successful output payload without changing its paths, branch
    /// lengths or items. Empty trees/branches are valid for any declared type.
    /// This is only a declared-type check, not an evaluator or a value budget.
    pub fn validate_output_tree(&self, source: PortRef, tree: &Tree) -> Result<(), PortGraphError> {
        let expected = self.output_type(source)?;
        for value in tree.branches.values().flatten() {
            let actual = value.kind();
            if !expected.accepts(actual) {
                return Err(PortGraphError::OutputValueTypeMismatch {
                    source,
                    actual,
                    expected,
                });
            }
        }
        Ok(())
    }

    /// Validate a partial set of independent output payloads. An absent port
    /// is left absent; no primary fallback, grafting or merging is performed.
    pub fn validate_output_trees(&self, trees: &PortTrees) -> Result<(), PortGraphError> {
        for (&source, tree) in trees {
            self.validate_output_tree(source, tree)?;
        }
        Ok(())
    }

    /// Index authored nodes and both directions of wiring for repeated reads.
    /// The snapshot holds references/copyable endpoints, not editable edges.
    /// Memory is proportional to authored nodes and wires, not ID magnitude.
    pub fn connection_index(&self) -> PortGraphIndex<'_> {
        let mut index = PortGraphIndex {
            nodes: self.metadata().nodes.iter().map(|n| (n.id, n)).collect(),
            incoming: BTreeMap::new(),
            outgoing: BTreeMap::new(),
        };
        for wire in self.wires() {
            index
                .incoming
                .entry(wire.to)
                .or_default()
                .entry(wire.input.as_str())
                .or_default()
                .push(wire.from);
            index.outgoing.entry(wire.from).or_default().push(wire);
        }
        index
    }

    /// Return existing downstream wires without exposing mutable graph state.
    pub fn outgoing(&self, source: PortRef) -> impl Iterator<Item = &Wire> {
        self.wires().iter().filter(move |wire| wire.from == source)
    }

    /// Append declarations atomically. No hard-coded count per node or dense
    /// ID indexing. Even unconnected extra declarations are retained on export
    /// through into_parts, and prevent a lossy legacy downgrade.
    pub fn declare_outputs(
        &mut self,
        node: NodeId,
        ports: &[OutputPort],
    ) -> Result<(), PortGraphError> {
        if self.metadata().node(node).is_none() {
            return Err(PortGraphError::UnknownNode(node));
        }
        let count: usize = self.parts.extra_outputs.values().map(Vec::len).sum();
        if ports.len() > MAX_EXTRA_OUTPUTS - count {
            return Err(PortGraphError::OutputLimit);
        }
        if ports.is_empty() {
            return Ok(());
        }
        let mut candidate = self.parts.extra_outputs.clone();
        candidate.entry(node).or_default().extend_from_slice(ports);
        connection_order(self.metadata(), self.wires(), &candidate)?;
        self.parts.extra_outputs = candidate;
        Ok(())
    }

    /// Compare and replace the additional output declarations in display order.
    /// Built-ins cannot be changed. Existing IDs and their types must remain;
    /// names and ordering may change, and new sparse IDs may be appended or
    /// inserted. Until durable retirement is available, removal is rejected
    /// even for an unwired output, so no stale endpoint can acquire new meaning.
    /// Declarations and all live wires remain unchanged on rejection.
    pub fn replace_extra_outputs(
        &mut self,
        node: NodeId,
        expected: &[OutputPort],
        next: &[OutputPort],
    ) -> Result<bool, PortGraphError> {
        if self.metadata().node(node).is_none() {
            return Err(PortGraphError::UnknownNode(node));
        }
        let old = self
            .extra_outputs()
            .get(&node)
            .map_or(&[][..], Vec::as_slice);
        if old != expected {
            return Err(PortGraphError::StaleOutputs);
        }
        if old == next {
            return Ok(false);
        }
        let count: usize = self.extra_outputs().values().map(Vec::len).sum();
        if next.len() > MAX_EXTRA_OUTPUTS - (count - old.len()) {
            return Err(PortGraphError::OutputLimit);
        }
        let next_types: BTreeMap<_, _> = next.iter().map(|port| (port.id, port.kind)).collect();
        for port in old {
            let source = PortRef {
                node,
                port: port.id,
            };
            match next_types.get(&port.id) {
                None => return Err(PortGraphError::OutputRemoval(source)),
                Some(&kind) if kind != port.kind => {
                    return Err(PortGraphError::OutputTypeChanged(source));
                }
                Some(_) => {}
            }
        }
        let mut candidate = self.parts.extra_outputs.clone();
        candidate.insert(node, next.to_vec());
        connection_order(self.metadata(), self.wires(), &candidate)?;
        self.parts.extra_outputs = candidate;
        Ok(true)
    }

    /// Ordered sources for one declared input. API calls accept the existing
    /// canonical key aliases; stored Wire keys are always canonical.
    pub fn incoming(&self, to: NodeId, input: &str) -> Result<Vec<PortRef>, PortGraphError> {
        let key = canonical_input(self.metadata(), to, input)?;
        Ok(self
            .wires()
            .iter()
            .filter(|wire| wire.to == to && wire.input == key)
            .map(|wire| wire.from)
            .collect())
    }

    /// Append one source. Exact duplicate endpoints on the same input are
    /// rejected; different outputs of the same node remain distinct.
    pub fn connect(
        &mut self,
        from: PortRef,
        to: NodeId,
        input: &str,
    ) -> Result<(), PortGraphError> {
        let old = self.incoming(to, input)?;
        let mut next = old.clone();
        next.push(from);
        self.replace_inputs(to, input, &old, &next)?;
        Ok(())
    }

    /// Remove precisely one endpoint; absence is a no-op, not a broad clear.
    pub fn disconnect(
        &mut self,
        from: PortRef,
        to: NodeId,
        input: &str,
    ) -> Result<bool, PortGraphError> {
        let old = self.incoming(to, input)?;
        let mut next = old.clone();
        next.retain(|source| *source != from);
        self.replace_inputs(to, input, &old, &next)
    }

    /// Replace one existing endpoint in its fan-in position. A missing old
    /// endpoint is rejected, and an identical replacement is a no-op.
    pub fn reconnect(
        &mut self,
        old: PortRef,
        new: PortRef,
        to: NodeId,
        input: &str,
    ) -> Result<bool, PortGraphError> {
        let current = self.incoming(to, input)?;
        let index = current
            .iter()
            .position(|source| *source == old)
            .ok_or(PortGraphError::MissingWire)?;
        let mut next = current.clone();
        next[index] = new;
        self.replace_inputs(to, input, &current, &next)
    }

    /// Compare-and-replace a complete input sequence. Supports reorder,
    /// insertion, removal and clear, with no partial mutation on failure.
    /// Only per-input order is semantic; other inputs retain relative order.
    pub fn replace_inputs(
        &mut self,
        to: NodeId,
        input: &str,
        expected: &[PortRef],
        next: &[PortRef],
    ) -> Result<bool, PortGraphError> {
        self.replace_inputs_batch(&[InputReplacement {
            to,
            input,
            expected,
            next,
        }])
    }

    /// Compare every input against the same pre-edit snapshot, then validate
    /// the final graph once. An intermediate cycle during a multi-input
    /// rewire is irrelevant; a cycle in the final graph is always rejected.
    /// Duplicate target inputs (including aliases) are invalid. Unchanged
    /// inputs keep their relative wire order. On failure, no edges
    /// are changed. New input sequences appear at the first old wire, or
    /// at the end in request order if previously empty.
    pub fn replace_inputs_batch(
        &mut self,
        edits: &[InputReplacement<'_>],
    ) -> Result<bool, PortGraphError> {
        if edits.len() > MAX_INPUT_EDITS {
            return Err(PortGraphError::EditLimit);
        }
        if edits.is_empty() {
            return Ok(false);
        }
        let nodes: BTreeMap<_, _> = self.metadata().nodes.iter().map(|n| (n.id, n)).collect();
        let mut indices = BTreeMap::<NodeId, BTreeMap<&str, usize>>::new();
        let mut keys = Vec::with_capacity(edits.len());
        for (index, edit) in edits.iter().enumerate() {
            let node = nodes
                .get(&edit.to)
                .ok_or(PortGraphError::UnknownNode(edit.to))?;
            let key = canonical_input_for_node(node, edit.input)?;
            if indices
                .entry(edit.to)
                .or_default()
                .insert(key, index)
                .is_some()
            {
                return Err(PortGraphError::DuplicateInputEdit {
                    node: edit.to,
                    key: key.to_owned(),
                });
            }
            keys.push(key);
        }
        let lookup = |wire: &Wire| {
            indices
                .get(&wire.to)
                .and_then(|inputs| inputs.get(wire.input.as_str()))
                .copied()
        };
        let mut current = vec![Vec::new(); edits.len()];
        for wire in self.wires() {
            if let Some(index) = lookup(wire) {
                current[index].push(wire.from);
            }
        }

        let mut remaining = self.wires().len();
        let mut added = 0usize;
        let mut changed = vec![false; edits.len()];
        for (index, edit) in edits.iter().enumerate() {
            let old = current[index].as_slice();
            if old != edit.expected {
                return Err(PortGraphError::StaleInput);
            }
            if old != edit.next {
                changed[index] = true;
                remaining -= old.len();
                added = added.saturating_add(edit.next.len());
            }
        }
        if added > MAX_WIRES - remaining {
            return Err(PortGraphError::WireLimit);
        }
        if !changed.iter().any(|&value| value) {
            return Ok(false);
        }

        let emit = |candidate: &mut Vec<Wire>, index: usize| {
            let edit = &edits[index];
            candidate.extend(edit.next.iter().map(|&from| Wire {
                from,
                to: edit.to,
                input: keys[index].to_owned(),
            }));
        };
        let mut candidate = Vec::with_capacity(remaining + added);
        let mut emitted = vec![false; edits.len()];
        for wire in self.wires() {
            if let Some(index) = lookup(wire)
                && changed[index]
            {
                if !emitted[index] {
                    emit(&mut candidate, index);
                    emitted[index] = true;
                }
            } else {
                candidate.push(wire.clone());
            }
        }
        for (index, &was_changed) in changed.iter().enumerate() {
            if was_changed && !emitted[index] {
                emit(&mut candidate, index);
            }
        }

        connection_order(self.metadata(), &candidate, self.extra_outputs())?;
        self.parts.wires = candidate;
        Ok(true)
    }

    /// Deterministic, conservative node-level dependency order. This is a
    /// model invariant, not a scheduling algorithm or an output dependency plan.
    pub fn topological_order(&self) -> Result<Vec<NodeId>, PortGraphError> {
        connection_order(self.metadata(), self.wires(), self.extra_outputs())
    }

    /// Convert back only if all live edges are primary and each target has
    /// at most one source. Never silently select the first fan-in source.
    pub fn to_legacy(&self) -> Result<Graph, PortGraphError> {
        if self.extra_outputs().values().any(|ports| !ports.is_empty()) {
            return Err(PortGraphError::NotLegacyRepresentable);
        }
        let mut graph = self.metadata().clone();
        let indices: BTreeMap<_, _> = graph
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.id, index))
            .collect();
        for wire in self.wires() {
            let index = *indices
                .get(&wire.to)
                .ok_or(PortGraphError::UnknownNode(wire.to))?;
            if wire.from.port != PRIMARY_PORT
                || graph.nodes[index]
                    .inputs
                    .insert(wire.input.clone(), wire.from.node)
                    .is_some()
            {
                return Err(PortGraphError::NotLegacyRepresentable);
            }
        }
        graph.validate().map_err(PortGraphError::InvalidLegacy)?;
        Ok(graph)
    }
}

fn canonical_input(graph: &Graph, to: NodeId, input: &str) -> Result<&'static str, PortGraphError> {
    let node = graph.node(to).ok_or(PortGraphError::UnknownNode(to))?;
    canonical_input_for_node(node, input)
}

fn canonical_input_for_node(node: &Node, input: &str) -> Result<&'static str, PortGraphError> {
    input_spec_for_node(node, input).map(|spec| spec.key)
}

fn input_spec_for_node(node: &Node, input: &str) -> Result<&'static InputSpec, PortGraphError> {
    let key = node.kind.canonical_input_key(input);
    node.kind
        .spec()
        .inputs
        .iter()
        .find(|spec| spec.key == key)
        .ok_or_else(|| PortGraphError::UnknownInput {
            node: node.id,
            key: input.to_owned(),
        })
}

/// Whether a tagged document's wires form a cycle under the same conservative
/// node-level order as `PortGraph` (hidden remote dependencies included).
pub(super) fn has_node_cycle(project: &PortProject) -> bool {
    matches!(
        connection_order(&project.project.graph, &project.wires, &ExtraOutputs::new()),
        Err(PortGraphError::Cycle)
    )
}

fn named_dependencies(graph: &Graph, live_senders: &BTreeSet<NodeId>) -> Vec<(NodeId, NodeId)> {
    // A named receiver depends on every source of its unique sender's value.
    // Use the sender as an intermediate dependency instead of expanding all
    // sender-source/receiver pairs. A live sender has only its value input,
    // so this preserves cycle detection while bounding edge count. Duplicate
    // and empty names remain diagnostics, matching the legacy remote model.
    let mut senders = BTreeMap::<&str, Option<&Node>>::new();
    for node in &graph.nodes {
        if node.kind == NodeKind::RemoteSend {
            senders
                .entry(node.script.as_str())
                .and_modify(|sender| *sender = None)
                .or_insert(Some(node));
        }
    }
    let mut edges = Vec::new();
    for node in &graph.nodes {
        if node.kind != NodeKind::RemoteReceive
            || node.baked.is_some()
            || node.script.trim().is_empty()
        {
            continue;
        }
        if let Some(sender) = senders.get(node.script.as_str()).copied().flatten()
            && (sender.baked.is_some() || live_senders.contains(&sender.id))
        {
            edges.push((sender.id, node.id));
        }
    }
    edges
}

/// Reject a changed conservative dependency that lies in a final node-level
/// cycle. Historical cycles remain editable without authorizing unrelated ones.
pub(super) fn has_new_node_cycle(before: &PortProject, after: &PortProject) -> bool {
    if !has_node_cycle(after) {
        return false;
    }
    if !has_node_cycle(before) {
        return true;
    }
    let edges = |project: &PortProject| {
        let graph = &project.project.graph;
        let remote_sends: BTreeSet<_> = graph
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::RemoteSend)
            .map(|n| n.id)
            .collect();
        let live_senders: BTreeSet<_> = project
            .wires
            .iter()
            .filter(|w| w.input == crate::remote_nodes::VALUE_KEY && remote_sends.contains(&w.to))
            .map(|w| w.to)
            .collect();
        project
            .wires
            .iter()
            .map(|w| (w.from.node, w.to))
            .chain(named_dependencies(graph, &live_senders))
            .collect::<BTreeSet<_>>()
    };
    let original = edges(before);
    let final_edges = edges(after);
    let added: Vec<_> = final_edges.difference(&original).copied().collect();
    if added.is_empty() {
        return false;
    }
    let ids: BTreeMap<_, _> = after
        .project
        .graph
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id, i))
        .collect();
    let mut forward = vec![Vec::new(); ids.len()];
    let mut reverse = vec![Vec::new(); ids.len()];
    for (from, to) in final_edges {
        let (u, v) = (ids[&from], ids[&to]);
        forward[u].push(v);
        reverse[v].push(u);
    }
    let component = strongly_connected_components(&forward, &reverse);
    added
        .into_iter()
        .any(|(u, v)| component[ids[&u]] == component[ids[&v]])
}

/// Iterative Kosaraju on dense adjacency. Topology limits permit deep graphs,
/// so do not recurse or traverse the entire graph once per activated receiver.
fn strongly_connected_components(forward: &[Vec<usize>], reverse: &[Vec<usize>]) -> Vec<usize> {
    let mut seen = vec![false; forward.len()];
    let mut finish_order = Vec::with_capacity(forward.len());
    let mut dfs = Vec::new();
    for start in 0..forward.len() {
        if std::mem::replace(&mut seen[start], true) {
            continue;
        }
        dfs.push((start, 0));
        while let Some((at, next)) = dfs.last_mut() {
            if let Some(&child) = forward[*at].get(*next) {
                *next += 1;
                if !std::mem::replace(&mut seen[child], true) {
                    dfs.push((child, 0));
                }
            } else {
                finish_order.push(*at);
                dfs.pop();
            }
        }
    }
    let mut component = vec![usize::MAX; forward.len()];
    let mut pending = Vec::new();
    for root in finish_order.into_iter().rev() {
        if component[root] != usize::MAX {
            continue;
        }
        component[root] = root;
        pending.push(root);
        while let Some(at) = pending.pop() {
            for &parent in &reverse[at] {
                if component[parent] == usize::MAX {
                    component[parent] = root;
                    pending.push(parent);
                }
            }
        }
    }
    component
}

fn connection_order(
    graph: &Graph,
    wires: &[Wire],
    extra: &ExtraOutputs,
) -> Result<Vec<NodeId>, PortGraphError> {
    if wires.len() > MAX_WIRES {
        return Err(PortGraphError::WireLimit);
    }
    let mut extra_count = 0usize;
    for ports in extra.values() {
        extra_count = extra_count.saturating_add(ports.len());
        if extra_count > MAX_EXTRA_OUTPUTS {
            return Err(PortGraphError::OutputLimit);
        }
    }

    let nodes: BTreeMap<_, _> = graph.nodes.iter().map(|node| (node.id, node)).collect();
    let mut outputs = BTreeMap::<PortRef, DataType>::new();
    for node in &graph.nodes {
        for port in declared_outputs(node.kind) {
            let endpoint = PortRef {
                node: node.id,
                port: port.id,
            };
            outputs.insert(endpoint, port.kind);
        }
    }
    for (&id, ports) in extra {
        let node = nodes.get(&id).ok_or(PortGraphError::UnknownNode(id))?;
        for port in ports {
            let endpoint = PortRef {
                node: id,
                port: port.id,
            };
            if node.baked.is_some() {
                return Err(PortGraphError::BakedOutput(endpoint));
            }
            if outputs.insert(endpoint, port.kind).is_some() {
                return Err(PortGraphError::DuplicateOutput(endpoint));
            }
        }
    }

    let mut indegree: BTreeMap<_, usize> = nodes.keys().map(|&id| (id, 0)).collect();
    let mut children = BTreeMap::<NodeId, Vec<NodeId>>::new();
    let mut edge = |from: NodeId, to: NodeId| -> Result<(), PortGraphError> {
        let degree = indegree
            .get_mut(&to)
            .ok_or(PortGraphError::UnknownNode(to))?;
        *degree += 1;
        children.entry(from).or_default().push(to);
        Ok(())
    };
    let mut seen = BTreeSet::new();
    let mut live_senders = BTreeSet::new();
    for wire in wires {
        let source = nodes
            .get(&wire.from.node)
            .ok_or(PortGraphError::UnknownNode(wire.from.node))?;
        let actual = *outputs
            .get(&wire.from)
            .ok_or(PortGraphError::UnknownOutput(wire.from))?;
        if source.baked.is_some()
            && source.kind == NodeKind::SetDispatch
            && wire.from.port != PRIMARY_PORT
        {
            return Err(PortGraphError::BakedOutput(wire.from));
        }
        let target = nodes
            .get(&wire.to)
            .ok_or(PortGraphError::UnknownNode(wire.to))?;
        if target.baked.is_some() {
            return Err(PortGraphError::BakedTarget(wire.to));
        }
        let expected = target
            .kind
            .spec()
            .inputs
            .iter()
            .find(|spec| spec.key == wire.input)
            .ok_or_else(|| PortGraphError::UnknownInput {
                node: wire.to,
                key: wire.input.clone(),
            })?
            .kind;
        if !expected.accepts(actual) {
            return Err(PortGraphError::TypeMismatch {
                source: wire.from,
                actual,
                expected,
            });
        }
        if !seen.insert((wire.to, wire.input.as_str(), wire.from)) {
            return Err(PortGraphError::DuplicateWire(wire.clone()));
        }
        if target.kind == NodeKind::RemoteSend && wire.input == crate::remote_nodes::VALUE_KEY {
            live_senders.insert(wire.to);
        }
        edge(wire.from.node, wire.to)?;
    }

    for (from, to) in named_dependencies(graph, &live_senders) {
        edge(from, to)?;
    }

    let mut ready: BTreeSet<_> = indegree
        .iter()
        .filter_map(|(&id, &degree)| (degree == 0).then_some(id))
        .collect();
    let mut order = Vec::with_capacity(nodes.len());
    while let Some(id) = ready.pop_first() {
        order.push(id);
        if let Some(next) = children.get(&id) {
            for child in next {
                let degree = indegree
                    .get_mut(child)
                    .ok_or(PortGraphError::UnknownNode(*child))?;
                *degree -= 1;
                if *degree == 0 {
                    ready.insert(*child);
                }
            }
        }
    }
    if order.len() != nodes.len() {
        return Err(PortGraphError::Cycle);
    }
    Ok(order)
}
