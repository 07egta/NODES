//! Host-owned authorization and bounded inspection for untrusted graph edits.
//! Transport-independent: no I/O, model provider, history or UI side effects.
//! A host must hold its session lock while preparing/committing and must advance
//! the revision when a commit succeeds. Never deserialize Policy from an AI.
use super::{Edit, Request, apply, validate_safe_with_cancel};
use crate::diagnostics::{DiagnosticSummary, diagnose_cancellable};
use crate::engine::{Evaluation, Evaluator};
use crate::model::{DataType, Graph, Node, NodeId, NodeKind, Value};
use crate::persistence::Project;
use crate::project_diff::{self, Report};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};

pub const MAX_GUARDED_NODES: usize = 512;
pub const MAX_GUARDED_EDITS: usize = 128;
pub const MAX_SNAPSHOT_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_INSPECTION_PAGE: usize = 32;

#[derive(Debug, Serialize)]
pub struct GuardError {
    pub code: &'static str,
    pub message: String,
}

impl std::fmt::Display for GuardError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for GuardError {}

fn error(code: &'static str, message: impl Into<String>) -> GuardError {
    GuardError {
        code,
        message: message.into(),
    }
}

fn poll(cancel: &(dyn Fn() -> bool + Sync)) -> Result<(), GuardError> {
    if cancel() {
        Err(error("cancelled", "operation cancelled"))
    } else {
        Ok(())
    }
}

/// Both values are supplied by the trusted host, not by the model. The session
/// must identify the document instance, not merely a file name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub session: u64,
    pub revision: u64,
}

/// Existing nodes in this set may be directly modified or transitively
/// affected. Other nodes may be read as wire sources. An empty set grants no
/// existing-node writes. Additions and destructive actions need explicit grants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Policy {
    pub writable_existing: BTreeSet<NodeId>,
    pub max_edits: usize,
    pub max_new_nodes: usize,
    pub allow_remove: bool,
    pub allow_disconnect: bool,
    pub allow_replace_wire: bool,
    pub require_successful_evaluation: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            writable_existing: BTreeSet::new(),
            max_edits: MAX_GUARDED_EDITS,
            max_new_nodes: 0,
            allow_remove: false,
            allow_disconnect: false,
            allow_replace_wire: false,
            require_successful_evaluation: true,
        }
    }
}

struct BoundedBytes(Vec<u8>);

impl Write for BoundedBytes {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_SNAPSHOT_BYTES.saturating_sub(self.0.len()) {
            return Err(io::Error::other("graph snapshot exceeds byte limit"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn checked_snapshot(
    graph: &Graph,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<Vec<u8>, GuardError> {
    poll(cancel)?;
    if graph.nodes.len() > MAX_GUARDED_NODES {
        return Err(error("budget", "graph exceeds guarded node limit"));
    }
    let mut bytes = BoundedBytes(Vec::new());
    serde_json::to_writer(&mut bytes, graph).map_err(|e| error("snapshot", e.to_string()))?;
    poll(cancel)?;
    validate_safe_with_cancel(graph, cancel).map_err(|e| error("invalid_graph", e))?;
    poll(cancel)?;
    Ok(bytes.0)
}

fn target<'a>(
    graph: &'a Graph,
    policy: &Policy,
    additions: &BTreeSet<&str>,
    reference: &str,
) -> Result<Option<&'a Node>, GuardError> {
    if reference.len() > 64 {
        return Err(error("invalid_reference", "node reference exceeds limit"));
    }
    if additions.contains(reference) {
        return Ok(None);
    }
    let id: NodeId = reference
        .parse()
        .map_err(|_| error("invalid_reference", "unknown node reference"))?;
    if id.to_string() != reference {
        return Err(error("invalid_reference", "noncanonical node reference"));
    }
    let node = graph
        .node(id)
        .ok_or_else(|| error("invalid_reference", "unknown node ID"))?;
    if !policy.writable_existing.contains(&id) {
        return Err(error("scope", "existing target is outside writable scope"));
    }
    if node.baked.is_some() {
        return Err(error("fixed_node", "fixed nodes are read-only"));
    }
    Ok(Some(node))
}

fn input_length(input: &str) -> Result<(), GuardError> {
    if input.len() > 128 {
        return Err(error("invalid_reference", "input key exceeds limit"));
    }
    Ok(())
}

fn preflight(
    graph: &Graph,
    request: &Request,
    policy: &Policy,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<(), GuardError> {
    if request.edits.len() > policy.max_edits.min(MAX_GUARDED_EDITS) {
        return Err(error("budget", "too many guarded edits"));
    }
    let mut additions = BTreeSet::new();
    let mut added_count = 0usize;
    for edit in &request.edits {
        poll(cancel)?;
        match edit {
            Edit::Add { alias, .. } => {
                added_count += 1;
                if added_count > policy.max_new_nodes
                    || graph.nodes.len() + added_count > MAX_GUARDED_NODES
                {
                    return Err(error("budget", "node addition exceeds permission or limit"));
                }
                if alias.len() > 64 {
                    return Err(error("invalid_reference", "alias exceeds limit"));
                }
                additions.insert(alias.as_str());
            }
            Edit::Connect { from, to, input } => {
                input_length(input)?;
                if from.len() > 64 {
                    return Err(error("invalid_reference", "source reference exceeds limit"));
                }
                if let Some(node) = target(graph, policy, &additions, to)?
                    && node
                        .inputs
                        .contains_key(node.kind.canonical_input_key(input))
                    && !policy.allow_replace_wire
                {
                    return Err(error(
                        "destructive",
                        "replacing an existing wire is not granted",
                    ));
                }
            }
            Edit::Set { node, input, .. } | Edit::Reset { node, input } => {
                input_length(input)?;
                target(graph, policy, &additions, node)?;
            }
            Edit::Move { node, .. } => {
                target(graph, policy, &additions, node)?;
            }
            Edit::Disconnect { to, input } => {
                input_length(input)?;
                target(graph, policy, &additions, to)?;
                if !policy.allow_disconnect {
                    return Err(error("destructive", "disconnect is not granted"));
                }
            }
            Edit::Remove { node } => {
                if !policy.allow_remove {
                    return Err(error("destructive", "remove is not granted"));
                }
                if let Some(n) = target(graph, policy, &additions, node)? {
                    // Graph::remove also clears saved wires of fixed nodes.
                    // This side effect is not represented by the v1 diff.
                    if graph.nodes.iter().any(|other| {
                        other
                            .baked
                            .as_ref()
                            .is_some_and(|b| b.inputs.values().any(|id| *id == n.id))
                    }) || graph.groups.iter().any(|g| g.nodes.contains(&n.id))
                    {
                        return Err(error(
                            "protected_reference",
                            "remove would alter fixed wires or groups",
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

fn run_evaluation(
    graph: &Graph,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<Evaluation, GuardError> {
    poll(cancel)?;
    let evaluation = Evaluator::default().evaluate(graph, cancel);
    if evaluation.cancelled {
        return Err(error("cancelled", "evaluation cancelled"));
    }
    poll(cancel)?;
    Ok(evaluation)
}

/// An immutable, single-use approval object. No caller can substitute another
/// candidate or request after inspecting the report. Dropping it discards edits.
pub struct PreparedEdit {
    stamp: Stamp,
    policy: Policy,
    original: Vec<u8>,
    candidate: Graph,
    aliases: BTreeMap<String, NodeId>,
    report: Report,
    evaluated: bool,
}

impl PreparedEdit {
    /// Native diff; adapters should encode NodeId values losslessly as strings.
    pub fn report(&self) -> &Report {
        &self.report
    }

    pub fn aliases(&self) -> &BTreeMap<String, NodeId> {
        &self.aliases
    }

    pub fn evaluated(&self) -> bool {
        self.evaluated
    }

    /// Call under the same exclusive host session/revision lock used for human
    /// edits. Consumes the approved candidate. No evaluator or external effects
    /// run after assignment. The host advances its revision on success.
    pub fn commit(
        self,
        graph: &mut Graph,
        current: Stamp,
        policy: &Policy,
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<BTreeMap<String, NodeId>, GuardError> {
        poll(cancel)?;
        if current != self.stamp || policy != &self.policy {
            return Err(error("stale", "session, revision or permission changed"));
        }
        if checked_snapshot(graph, cancel)? != self.original {
            return Err(error("stale", "graph changed after preview"));
        }
        poll(cancel)?;
        *graph = self.candidate;
        Ok(self.aliases)
    }
}

/// Validate against the existing v1 editor, compute the real native diff and
/// enforce both direct and downstream scope. Evaluation, if required, runs
/// only against the detached candidate. Failure leaves the original untouched.
pub fn prepare(
    graph: &Graph,
    stamp: Stamp,
    request: &Request,
    policy: &Policy,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<PreparedEdit, GuardError> {
    let original = checked_snapshot(graph, cancel)?;
    preflight(graph, request, policy, cancel)?;
    let mut candidate = graph.clone();
    let aliases = apply(&mut candidate, request).map_err(|e| error("invalid_edit", e))?;
    checked_snapshot(&candidate, cancel)?;
    // No annotation or fixed-value changes are authorized by this API.
    if candidate.groups != graph.groups || candidate.notes != graph.notes {
        return Err(error("scope", "annotation changes are not granted"));
    }
    let report = project_diff::compare(
        &Project::new("guarded", graph.clone()),
        &Project::new("guarded", candidate.clone()),
        false,
    )
    .map_err(|e| error("invalid_diff", e))?;
    let existing: BTreeSet<_> = graph.nodes.iter().map(|n| n.id).collect();
    for id in report
        .changes
        .iter()
        .filter_map(|change| change.node_id)
        .chain(report.affected_before.iter().copied())
        .chain(report.affected_after.iter().copied())
    {
        if existing.contains(&id) && !policy.writable_existing.contains(&id) {
            return Err(error(
                "scope",
                "edit affects an existing node outside writable scope",
            ));
        }
    }
    poll(cancel)?;
    if policy.require_successful_evaluation {
        let evaluation = run_evaluation(&candidate, cancel)?;
        for node in &candidate.nodes {
            poll(cancel)?;
            if node.off {
                continue;
            }
            match evaluation.outputs.get(&node.id) {
                Some(Ok(_)) => {}
                Some(Err(message)) => {
                    return Err(error(
                        "evaluation_failed",
                        format!("node {}: {}", node.id, bounded_message(message)),
                    ));
                }
                None => return Err(error("evaluation_failed", "enabled node has no result")),
            }
        }
    }
    poll(cancel)?;
    Ok(PreparedEdit {
        stamp,
        policy: policy.clone(),
        original,
        candidate,
        aliases,
        report,
        evaluated: policy.require_successful_evaluation,
    })
}

fn bounded_message(message: &str) -> String {
    message.chars().take(1024).collect()
}

#[derive(Debug, Serialize)]
pub struct InputState {
    pub key: &'static str,
    pub kind: DataType,
    pub access: &'static str,
    pub default: Option<f64>,
    pub minimum: f64,
    pub maximum: f64,
    pub integer: bool,
    pub source: Option<String>,
    pub parameter: Option<f64>,
}

#[derive(Debug, Default, Serialize)]
pub struct OutputStats {
    pub branches: usize,
    pub empty_branches: usize,
    pub items: usize,
    pub kinds: BTreeMap<&'static str, usize>,
    pub mesh_vertices: usize,
    pub mesh_triangles: usize,
    pub brep_faces: usize,
    pub curve_display_points: usize,
}

#[derive(Debug, Serialize)]
pub struct NodeView {
    pub id: String,
    pub kind: NodeKind,
    pub label: &'static str,
    pub inputs: Vec<InputState>,
    pub output: DataType,
    pub downstream: Vec<String>,
    pub fixed: bool,
    pub disabled: bool,
    pub status: &'static str,
    pub stats: Option<OutputStats>,
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Inspection {
    pub session: String,
    pub revision: String,
    pub node_count: usize,
    pub offset: usize,
    pub next_offset: Option<usize>,
    pub nodes: Vec<NodeView>,
    pub diagnostics: Option<DiagnosticSummary>,
}

fn stats(
    tree: &crate::model::Tree,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<OutputStats, GuardError> {
    let mut stats = OutputStats {
        branches: tree.branches.len(),
        ..OutputStats::default()
    };
    for branch in tree.branches.values() {
        poll(cancel)?;
        if branch.is_empty() {
            stats.empty_branches += 1;
        }
        for value in branch {
            poll(cancel)?;
            let kind = match value {
                Value::Number(_) => "number",
                Value::Point(_) => "point",
                Value::Curve(c) => {
                    stats.curve_display_points =
                        stats.curve_display_points.saturating_add(c.points.len());
                    "curve"
                }
                Value::Mesh(m) => {
                    stats.mesh_vertices = stats.mesh_vertices.saturating_add(m.vertices.len());
                    stats.mesh_triangles = stats.mesh_triangles.saturating_add(m.triangles.len());
                    "mesh"
                }
                Value::Surface(_) => "surface",
                Value::Solid(_) => "solid",
                Value::Brep(b) => {
                    stats.brep_faces = stats.brep_faces.saturating_add(b.face_count());
                    "brep"
                }
                Value::Cage(_) => "cage",
                Value::Gcode(_) => "gcode",
                Value::Plane(_) => "plane",
                Value::Path(_) => "path",
                Value::Null => "null",
                Value::Text(_) => "text",
            };
            stats.items = stats.items.saturating_add(1);
            let count = stats.kinds.entry(kind).or_default();
            *count = count.saturating_add(1);
        }
    }
    Ok(stats)
}

/// Page by sorted native ID. Read permission and evaluation permission are
/// separate host decisions; this function does not grant either. No geometry
/// payloads, scripts, fixed data, or user file paths are returned. With
/// evaluate=false no node is executed and no errors are inferred.
pub fn inspect(
    graph: &Graph,
    stamp: Stamp,
    offset: usize,
    limit: usize,
    evaluate: bool,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<Inspection, GuardError> {
    checked_snapshot(graph, cancel)?;
    if limit == 0 || limit > MAX_INSPECTION_PAGE || offset > graph.nodes.len() {
        return Err(error("pagination", "invalid inspection offset or limit"));
    }
    let evaluation = if evaluate {
        Some(run_evaluation(graph, cancel)?)
    } else {
        None
    };
    let diagnostics = if let Some(e) = &evaluation {
        Some(
            diagnose_cancellable(graph, e, cancel)
                .ok_or_else(|| error("cancelled", "diagnostics cancelled"))?
                .summary,
        )
    } else {
        None
    };
    let mut ordered: Vec<_> = graph.nodes.iter().collect();
    ordered.sort_unstable_by_key(|n| n.id);
    let mut children: BTreeMap<NodeId, BTreeSet<NodeId>> = BTreeMap::new();
    for n in &ordered {
        for source in n.inputs.values() {
            children.entry(*source).or_default().insert(n.id);
        }
    }
    let end = (offset + limit).min(ordered.len());
    let mut nodes = Vec::with_capacity(end - offset);
    for n in &ordered[offset..end] {
        poll(cancel)?;
        let spec = n.kind.spec();
        let inputs = spec
            .inputs
            .iter()
            .enumerate()
            .map(|(index, p)| InputState {
                key: p.key,
                kind: p.kind,
                access: crate::node_access::for_input(n.kind, index)
                    .map_or("Unknown", |a| a.label()),
                default: p.default,
                minimum: p.min,
                maximum: p.max,
                integer: p.integer,
                source: n.inputs.get(p.key).map(ToString::to_string),
                parameter: n.params.get(p.key).copied(),
            })
            .collect();
        let downstream = children
            .get(&n.id)
            .into_iter()
            .flatten()
            .map(ToString::to_string)
            .collect();
        let (status, data, message) = if n.off {
            ("disabled", None, None)
        } else {
            match evaluation.as_ref().and_then(|e| e.outputs.get(&n.id)) {
                Some(Ok(tree)) => ("ok", Some(stats(tree, cancel)?), None),
                Some(Err(message)) => ("error", None, Some(bounded_message(message))),
                None => ("unevaluated", None, None),
            }
        };
        nodes.push(NodeView {
            id: n.id.to_string(),
            kind: n.kind,
            label: spec.label,
            inputs,
            output: spec.output,
            downstream,
            fixed: n.baked.is_some(),
            disabled: n.off,
            status,
            stats: data,
            error: message,
        });
    }
    poll(cancel)?;
    Ok(Inspection {
        session: stamp.session.to_string(),
        revision: stamp.revision.to_string(),
        node_count: ordered.len(),
        offset,
        next_offset: (end < ordered.len()).then_some(end),
        nodes,
        diagnostics,
    })
}
