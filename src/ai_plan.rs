//! Provider-neutral, two-phase natural-language graph planning.
//! No model response can invoke evaluation, scripts, filesystem or network IO.

use crate::graph_api::{self, Edit, Request};
use crate::model::{InputSpec, NodeId, NodeKind};
use crate::persistence::{MAX_PROJECT_BYTES, Project};
use crate::project_diff::{self, Report};
use serde::{Serialize, Serializer};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

pub const MAX_PROMPT_BYTES: usize = 16 * 1024;
pub const MAX_CONTEXT_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_PLAN_BYTES: usize = 256 * 1024;
pub const MAX_PLAN_EDITS: usize = 256;

/// This is a protocol hint, not a security boundary. Validation is mandatory.
pub const PLAN_CONTRACT: &str = "Return only one JSON object with api_version:1 and edits:[]; \
    no prose, Markdown, code or extra fields. Use catalog kind identifiers and exact input keys. \
    Refer to existing nodes using their decimal ID strings; add new nodes with unique ASCII aliases. \
    Operations: add(alias,kind,position), connect(from,to,input), set(node,input,value), \
    reset(node,input), move(node,position), disconnect(to,input), remove(node). \
    Connections use the primary output. Set only declared numeric inputs, not wired inputs. \
    Do not replace a wire, disconnect or remove unless policy.allow_destructive is true. \
    Do not modify fixed nodes or existing nodes outside policy.editable_existing_ids (null means unrestricted). \
    Preserve unrelated nodes. If unable to satisfy the request, \
    return an empty edits array. The caller must review the preview before applying.";

#[derive(Clone, Debug, Default, Serialize)]
pub struct PlanPolicy {
    /// Opt-in by the host, not by the model. Also permits replacing an existing wire.
    pub allow_destructive: bool,
    /// Optional selection restriction; new aliases and read-only sources remain usable.
    #[serde(serialize_with = "serialize_ids")]
    pub editable_existing_ids: Option<BTreeSet<NodeId>>,
}

fn serialize_ids<S: Serializer>(
    ids: &Option<BTreeSet<NodeId>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    // Decimal strings preserve u64 IDs through JavaScript-based adapters.
    ids.as_ref()
        .map(|ids| ids.iter().map(ToString::to_string).collect::<Vec<_>>())
        .serialize(serializer)
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct PlanError {
    pub code: &'static str,
    pub message: String,
    /// Zero-based index when a particular operation can be identified.
    pub edit_index: Option<usize>,
    /// Advisory only; never silently substituted into a plan.
    pub suggestions: Vec<String>,
}

impl PlanError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            edit_index: None,
            suggestions: Vec::new(),
        }
    }

    fn at(mut self, index: usize) -> Self {
        self.edit_index = Some(index);
        self
    }

    fn with_suggestions(mut self, suggestions: Vec<String>) -> Self {
        self.suggestions = suggestions;
        self
    }
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for PlanError {}

/// Trusted host-supplied adapter. It receives only the bounded JSON context,
/// not a mutable graph, credentials, file paths or a tool execution interface.
/// Implementations own transport, authentication, timeout and cancellation.
/// The returned bytes are untrusted, even from a local model.
pub trait PlanProvider {
    fn generate(&mut self, context_json: &str) -> Result<Vec<u8>, String>;
}

#[derive(Serialize)]
struct NodeContext<'a> {
    id: String,
    kind: NodeKind,
    position: [f32; 2],
    params: &'a BTreeMap<String, f64>,
    inputs: BTreeMap<&'a str, String>,
    fixed: bool,
    disabled: bool,
}

#[derive(Serialize)]
struct Context<'a> {
    contract: &'static str,
    instruction: &'a str,
    policy: &'a PlanPolicy,
    max_edits: usize,
    catalog: graph_api::Catalog,
    nodes: Vec<NodeContext<'a>>,
}

fn snapshot(project: &Project) -> Result<Vec<u8>, PlanError> {
    // Compare serialized content, not PartialEq (which equates signed zero).
    let bytes = serde_json::to_vec(project)
        .map_err(|_| PlanError::new("snapshot", "cannot serialize project"))?;
    if bytes.len() > MAX_PROJECT_BYTES {
        return Err(PlanError::new("limit", "project exceeds snapshot budget"));
    }
    Ok(bytes)
}

fn validate_base(project: &Project) -> Result<(), PlanError> {
    project
        .validate()
        .and_then(|()| graph_api::validate_safe(&project.graph))
        .map_err(|e| PlanError::new("unsafe_project", e))
}

fn context(project: &Project, instruction: &str, policy: &PlanPolicy) -> Result<String, PlanError> {
    if instruction.trim().is_empty() || instruction.len() > MAX_PROMPT_BYTES {
        return Err(PlanError::new("prompt", "empty or oversized instruction"));
    }
    let ctx = Context {
        contract: PLAN_CONTRACT,
        instruction,
        policy,
        max_edits: MAX_PLAN_EDITS,
        catalog: graph_api::catalog(),
        nodes: project
            .graph
            .nodes
            .iter()
            .map(|n| NodeContext {
                id: n.id.to_string(),
                kind: n.kind,
                position: n.position,
                params: &n.params,
                inputs: n
                    .inputs
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.to_string()))
                    .collect(),
                fixed: n.baked.is_some(),
                disabled: n.off,
            })
            .collect(),
    };
    let json = serde_json::to_string(&ctx)
        .map_err(|_| PlanError::new("context", "cannot serialize model context"))?;
    if json.len() > MAX_CONTEXT_BYTES {
        return Err(PlanError::new("limit", "model context exceeds byte budget"));
    }
    Ok(json)
}

/// A validated, read-only preview. Its candidate cannot be changed by a model
/// or caller between inspection and commit. It is consumed by approval.
pub struct PreparedPlan {
    baseline: Vec<u8>,
    candidate: Project,
    report: Report,
    request: Request,
    aliases: BTreeMap<String, NodeId>,
}

impl PreparedPlan {
    pub fn candidate(&self) -> &Project {
        &self.candidate
    }

    pub fn diff(&self) -> &Report {
        &self.report
    }

    /// The validated typed operation sequence, available for detailed review.
    pub fn request(&self) -> &Request {
        &self.request
    }

    /// New aliases only; native IDs of existing nodes remain unchanged.
    pub fn aliases(&self) -> &BTreeMap<String, NodeId> {
        &self.aliases
    }

    /// Explicit host approval. Refuse stale plans even for presentation-only
    /// edits or a change from +0.0 to -0.0. No partial write on failure.
    pub fn commit(self, project: &mut Project) -> Result<(), PlanError> {
        if snapshot(project)? != self.baseline {
            return Err(PlanError::new("stale", "project changed after preview"));
        }
        *project = self.candidate;
        Ok(())
    }
}

/// Generate a preview using a local or remote adapter selected by the host.
/// Calling this method authorizes sharing the instruction and graph metadata
/// with that adapter. It does not authorize applying the response.
pub fn propose(
    project: &Project,
    instruction: &str,
    provider: &mut dyn PlanProvider,
    policy: PlanPolicy,
) -> Result<PreparedPlan, PlanError> {
    validate_base(project)?;
    let baseline = snapshot(project)?;
    let json = context(project, instruction, &policy)?;
    // Do not expose arbitrary provider error bodies (potentially credentials).
    let response = provider
        .generate(&json)
        .map_err(|_| PlanError::new("provider", "model adapter failed"))?;
    prepare_inner(project, baseline, &response, policy)
}

/// Validate an already obtained response against the exact project snapshot
/// used to request it. The host must retain that snapshot while awaiting an
/// asynchronous provider. No provider is invoked here.
pub fn prepare(
    project: &Project,
    response: &[u8],
    policy: PlanPolicy,
) -> Result<PreparedPlan, PlanError> {
    validate_base(project)?;
    prepare_inner(project, snapshot(project)?, response, policy)
}

fn prepare_inner(
    project: &Project,
    baseline: Vec<u8>,
    response: &[u8],
    policy: PlanPolicy,
) -> Result<PreparedPlan, PlanError> {
    if response.len() > MAX_PLAN_BYTES {
        return Err(PlanError::new("limit", "model response exceeds byte budget"));
    }
    let request = graph_api::parse_request(response).map_err(|_| parse_error(response))?;
    if request.edits.len() > MAX_PLAN_EDITS {
        return Err(PlanError::new("limit", "too many AI edits"));
    }
    preflight(project, &request, &policy)?;
    let mut candidate = project.clone();
    // The authoritative native transaction validates aliases, ranges, wiring,
    // cycles, capability restrictions and graph invariants once more.
    let aliases = graph_api::apply(&mut candidate.graph, &request)
        .map_err(|e| PlanError::new("invalid_graph", e))?
        .into_iter()
        .filter(|(alias, _)| !alias.bytes().all(|b| b.is_ascii_digit()))
        .collect();
    candidate
        .validate()
        .map_err(|e| PlanError::new("invalid_graph", e))?;
    snapshot(&candidate)?;
    let report = project_diff::compare(project, &candidate, false)
        .map_err(|e| PlanError::new("diff", e))?;
    Ok(PreparedPlan {
        baseline,
        candidate,
        report,
        request,
        aliases,
    })
}

// Parse errors are never recovered by rewriting the response. Inspect JSON
// solely to provide hints for an unknown kind; the typed parser remains final.
fn parse_error(bytes: &[u8]) -> PlanError {
    if let Ok(raw) = serde_json::from_slice::<Value>(bytes)
        && let Some(edits) = raw.get("edits").and_then(Value::as_array)
    {
        for (index, edit) in edits.iter().take(MAX_PLAN_EDITS).enumerate() {
            if edit.get("op").and_then(Value::as_str) != Some("add") {
                continue;
            }
            if let Some(kind) = edit.get("kind").and_then(Value::as_str)
                && serde_json::from_value::<NodeKind>(Value::String(kind.into())).is_err()
            {
                return PlanError::new("unknown_kind", "unknown node kind")
                    .at(index)
                    .with_suggestions(kind_suggestions(kind));
            }
        }
    }
    // Native parser errors may echo arbitrary provider fields. Bound the error
    // and avoid reflecting model output into UI/logs.
    PlanError::new("invalid_response", "expected strict versioned graph edit JSON")
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<_> = b.chars().collect();
    let mut row: Vec<_> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let saved = row[j + 1];
            row[j + 1] = (row[j] + 1)
                .min(saved + 1)
                .min(prev + (x != *y) as usize);
            prev = saved;
        }
    }
    row[b.len()]
}

fn suggestions<'a>(query: &str, keys: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    if query.is_empty() || query.len() > 64 {
        return Vec::new();
    }
    let query = query.to_ascii_lowercase();
    let cutoff = if query.len() < 3 {
        1
    } else if query.len() < 5 {
        2
    } else {
        3
    };
    let mut ranked: Vec<_> = keys
        .into_iter()
        .filter_map(|key| {
            let cost = distance(&query, &key.to_ascii_lowercase());
            (cost <= cutoff).then_some((cost, key))
        })
        .collect();
    ranked.sort_unstable();
    ranked.dedup();
    ranked.into_iter().take(3).map(|(_, k)| k.into()).collect()
}

fn kind_suggestions(query: &str) -> Vec<String> {
    if query.len() > 64 {
        return Vec::new();
    }
    let kinds: Vec<_> = graph_api::catalog()
        .nodes
        .into_iter()
        .filter_map(|n| match serde_json::to_value(n.kind).ok()? {
            Value::String(key) => Some((key, n.label)),
            _ => None,
        })
        .collect();
    let exact: Vec<_> = kinds
        .iter()
        .filter(|(_, label)| *label == query)
        .map(|(key, _)| key.clone())
        .take(3)
        .collect();
    if !exact.is_empty() {
        exact
    } else {
        suggestions(query, kinds.iter().map(|(key, _)| key.as_str()))
    }
}

struct Tracked {
    kind: NodeKind,
    existing_id: Option<NodeId>,
    fixed: bool,
    inputs: BTreeMap<String, String>,
}

fn editable<'a>(
    nodes: &'a mut BTreeMap<String, Tracked>,
    name: &str,
    policy: &PlanPolicy,
) -> Result<&'a mut Tracked, PlanError> {
    let node = nodes
        .get_mut(name)
        .ok_or_else(|| PlanError::new("unknown_node", "unknown node reference"))?;
    check_scope(node, policy)?;
    if node.fixed {
        return Err(PlanError::new("fixed_node", "fixed nodes cannot be edited"));
    }
    Ok(node)
}

fn check_scope(node: &Tracked, policy: &PlanPolicy) -> Result<(), PlanError> {
    if let Some(id) = node.existing_id
        && let Some(allowed) = &policy.editable_existing_ids
        && !allowed.contains(&id)
    {
        return Err(PlanError::new("scope", "existing node is outside the edit selection"));
    }
    Ok(())
}

fn port(kind: NodeKind, key: &str) -> Result<&'static InputSpec, PlanError> {
    let canonical = kind.canonical_input_key(key);
    let spec = kind.spec();
    spec.inputs
        .iter()
        .find(|p| p.key == canonical)
        .ok_or_else(|| {
            PlanError::new("unknown_input", "unknown input key")
                .with_suggestions(suggestions(key, spec.inputs.iter().map(|p| p.key)))
        })
}

fn numeric(node: &Tracked, key: &str, value: Option<f64>) -> Result<(), PlanError> {
    let p = port(node.kind, key)?;
    if p.default.is_none() {
        return Err(PlanError::new("parameter", "input has no numeric default"));
    }
    if p.key != key && value.is_some() {
        return Err(
            PlanError::new("unknown_input", "use the canonical parameter key")
                .with_suggestions(vec![p.key.into()]),
        );
    }
    if node.inputs.contains_key(p.key) {
        return Err(PlanError::new(
            "wired_parameter",
            "edit upstream or disconnect the input",
        ));
    }
    if let Some(v) = value
        && (!v.is_finite() || v < p.min || v > p.max || (p.integer && v.fract() != 0.0))
    {
        return Err(PlanError::new(
            "parameter",
            "numeric value is outside its declared range",
        ));
    }
    Ok(())
}

fn require_destructive(policy: &PlanPolicy) -> Result<(), PlanError> {
    if !policy.allow_destructive {
        return Err(PlanError::new(
            "policy",
            "destructive edit requires host opt-in",
        ));
    }
    Ok(())
}

/// Lightweight sequential shadow for actionable diagnostics and stricter
/// AI policy. Does not replace native Graph API validation or evaluation.
fn preflight(project: &Project, request: &Request, policy: &PlanPolicy) -> Result<(), PlanError> {
    let mut nodes: BTreeMap<_, _> = project
        .graph
        .nodes
        .iter()
        .map(|n| {
            (
                n.id.to_string(),
                Tracked {
                    kind: n.kind,
                    existing_id: Some(n.id),
                    fixed: n.baked.is_some(),
                    inputs: n
                        .inputs
                        .iter()
                        .map(|(k, v)| (n.kind.canonical_input_key(k).into(), v.to_string()))
                        .collect(),
                },
            )
        })
        .collect();
    let protected: BTreeSet<_> = project
        .graph
        .nodes
        .iter()
        .filter_map(|n| n.baked.as_ref())
        .flat_map(|b| b.inputs.values().map(ToString::to_string))
        .collect();
    let mut allocated: BTreeSet<_> = nodes.keys().cloned().collect();
    for (index, edit) in request.edits.iter().enumerate() {
        check_edit(&mut nodes, &mut allocated, &protected, edit, policy)
            .map_err(|e| e.at(index))?;
    }
    Ok(())
}

fn check_edit(
    nodes: &mut BTreeMap<String, Tracked>,
    allocated: &mut BTreeSet<String>,
    protected: &BTreeSet<String>,
    edit: &Edit,
    policy: &PlanPolicy,
) -> Result<(), PlanError> {
    match edit {
        Edit::Add { alias, kind, .. } => {
            if !graph_api::permitted(*kind) {
                return Err(PlanError::new(
                    "unsupported_kind",
                    "node is not in the safe catalog",
                ));
            }
            if !allocated.insert(alias.clone()) {
                return Err(PlanError::new("duplicate_alias", "node alias already used"));
            }
            nodes.insert(
                alias.clone(),
                Tracked {
                    kind: *kind,
                    existing_id: None,
                    fixed: false,
                    inputs: BTreeMap::new(),
                },
            );
        }
        Edit::Connect { from, to, input } => {
            let source = nodes
                .get(from)
                .ok_or_else(|| PlanError::new("unknown_node", "unknown source reference"))?
                .kind
                .spec()
                .output;
            let target = editable(nodes, to, policy)?;
            let p = port(target.kind, input)?;
            if !p.kind.accepts(source) {
                return Err(
                    PlanError::new("connection_type", "incompatible port types")
                        .with_suggestions(
                            target
                                .kind
                                .spec()
                                .inputs
                                .iter()
                                .filter(|p| p.kind.accepts(source))
                                .take(3)
                                .map(|p| p.key.into())
                                .collect(),
                        ),
                );
            }
            if target.inputs.get(p.key).is_some_and(|old| old != from) {
                require_destructive(policy)?;
            }
            target.inputs.insert(p.key.into(), from.clone());
        }
        Edit::Set { node, input, value } => {
            numeric(editable(nodes, node, policy)?, input, Some(*value))?;
        }
        Edit::Reset { node, input } => {
            numeric(editable(nodes, node, policy)?, input, None)?;
        }
        Edit::Move { node, .. } => {
            editable(nodes, node, policy)?;
        }
        Edit::Disconnect { to, input } => {
            require_destructive(policy)?;
            let target = editable(nodes, to, policy)?;
            let p = port(target.kind, input)?;
            if target.inputs.remove(p.key).is_none() {
                return Err(PlanError::new("connection", "input is not connected"));
            }
        }
        Edit::Remove { node } => {
            require_destructive(policy)?;
            editable(nodes, node, policy)?;
            if protected.contains(node) {
                return Err(PlanError::new(
                    "fixed_node",
                    "removal would change fixed-node history",
                ));
            }
            // Native remove also disconnects downstream consumers; it must not
            // indirectly mutate an existing node outside the host selection.
            for target in nodes.values() {
                if target.inputs.values().any(|source| source == node) {
                    check_scope(target, policy)?;
                }
            }
            nodes.remove(node);
            for target in nodes.values_mut() {
                target.inputs.retain(|_, source| source != node);
            }
        }
    }
    Ok(())
}
