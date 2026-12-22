//! Transport-independent, read-only AI inspection of an already evaluated document.
//! The host owns authorization, session identity and revision advancement. No evaluation,
//! file access, editing, or persistent identity allocation is performed here.
use crate::diagnostics::DiagnosticReport;
use crate::engine::Evaluation;
use crate::model::{DataType, Graph, Mesh, Node, NodeId, NodeKind, Tree, Value};
use crate::multi_port::{self, PortEvaluation, PortProject, PortRef};
use serde::{Deserialize, Serialize};
use solidcraft_geom::{Aabb3, Vec3};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub const MAX_PAGE_ITEMS: usize = 256;
pub const MAX_PAGE_BYTES: usize = 65_536;
pub const MIN_PAGE_BYTES: usize = 1024;
const MAX_TEXT_BYTES: usize = 512;
const MAX_QUERY_BYTES: usize = 256;

mod decimal {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(value: &u64, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&value.to_string())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
        let text = String::deserialize(deserializer)?;
        let value: u64 = text.parse().map_err(serde::de::Error::custom)?;
        if value.to_string() != text {
            return Err(serde::de::Error::custom("noncanonical decimal ID"));
        }
        Ok(value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Revision {
    pub session: String,
    #[serde(with = "decimal")]
    pub sequence: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Endpoint {
    #[serde(with = "decimal")]
    pub node: NodeId,
    pub port: u32,
}

impl From<PortRef> for Endpoint {
    fn from(port: PortRef) -> Self {
        Self {
            node: port.node,
            port: port.port,
        }
    }
}

impl Endpoint {
    pub fn primary(node: NodeId) -> Self {
        PortRef::primary(node).into()
    }

    fn last(node: NodeId) -> Self {
        Self {
            node,
            port: u32::MAX,
        }
    }
}

/// A logical item location, not a new persistent topology identifier.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemAddress {
    pub endpoint: Endpoint,
    pub path: Vec<u32>,
    pub item: usize,
}

/// An address can only be resolved against this exact session and revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapeRef {
    pub revision: Revision,
    pub address: ItemAddress,
}

#[derive(Clone, Debug, Default)]
pub struct Selection {
    pub nodes: BTreeSet<NodeId>,
    pub items: BTreeSet<ItemAddress>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadError {
    InvalidRevision,
    StaleRevision,
    InvalidPage,
    InvalidOffset,
    InvalidQuery,
    ResponseLimit,
    InvalidSnapshot,
    MissingNode,
    MissingOutput,
    FailedOutput,
    MissingBranch,
    MissingItem,
    UnsupportedTopology,
    AnalysisFailed,
    Cancelled,
    Serialization,
}

pub type ReadResult<T> = Result<T, ReadError>;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageRequest {
    pub revision: Revision,
    pub offset: usize,
    pub limit: usize,
    pub max_bytes: usize,
}

impl PageRequest {
    pub fn first(revision: Revision) -> Self {
        Self {
            revision,
            offset: 0,
            limit: 64,
            max_bytes: MAX_PAGE_BYTES,
        }
    }
}

/// Offsets are relative to the same query, ordering and snapshot. They are not
/// persistent cursor tokens. The byte ceiling covers compact JSON of this envelope.
#[derive(Clone, Debug, Serialize)]
pub struct Page<T> {
    pub revision: Revision,
    pub items: Vec<T>,
    pub next_offset: Option<usize>,
    pub truncated: bool,
}

fn json_size<T: Serialize>(value: &T) -> ReadResult<usize> {
    serde_json::to_vec(value)
        .map(|bytes| bytes.len())
        .map_err(|_| ReadError::Serialization)
}

fn validate_request(revision: &Revision, request: &PageRequest) -> ReadResult<()> {
    if revision != &request.revision {
        return Err(ReadError::StaleRevision);
    }
    if !(1..=MAX_PAGE_ITEMS).contains(&request.limit)
        || !(MIN_PAGE_BYTES..=MAX_PAGE_BYTES).contains(&request.max_bytes)
    {
        return Err(ReadError::InvalidPage);
    }
    Ok(())
}

fn page<T: Serialize>(
    revision: &Revision,
    request: &PageRequest,
    rows: impl Iterator<Item = T>,
) -> ReadResult<Page<T>> {
    validate_request(revision, request)?;
    let mut rows = rows;
    // Skip without constructing all preceding projected rows. For Map over
    // a filtered iterator, nth scans predicates but only projects its last
    // skipped item. Exact-end offsets still return an empty final page.
    if request.offset != 0 && rows.nth(request.offset - 1).is_none() {
        return Err(ReadError::InvalidOffset);
    }
    let mut rows = rows.peekable();
    let mut result = Page {
        revision: revision.clone(),
        items: Vec::new(),
        next_offset: Some(usize::MAX),
        truncated: true,
    };
    // Reserve the longest possible decimal offset and the longer boolean spelling.
    let mut bytes = json_size(&result)? + 1;
    while result.items.len() < request.limit {
        let Some(row) = rows.peek() else { break };
        let cost = json_size(row)? + usize::from(!result.items.is_empty());
        if bytes.saturating_add(cost) > request.max_bytes {
            if result.items.is_empty() {
                return Err(ReadError::ResponseLimit);
            }
            break;
        }
        bytes += cost;
        if let Some(row) = rows.next() {
            result.items.push(row);
        }
    }
    result.truncated = rows.peek().is_some();
    result.next_offset = result
        .truncated
        .then_some(request.offset.saturating_add(result.items.len()));
    if json_size(&result)? > request.max_bytes {
        return Err(ReadError::ResponseLimit);
    }
    Ok(result)
}

#[derive(Clone, Debug, Serialize)]
pub struct TextPreview {
    pub text: String,
    pub truncated: bool,
}

fn text_preview(value: &str) -> TextPreview {
    let mut end = value.len().min(MAX_TEXT_BYTES);
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    TextPreview {
        text: value[..end].to_owned(),
        truncated: end != value.len(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Disabled,
    Failed,
    Available,
    NotEvaluated,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeFilter {
    pub query: Option<String>,
    pub kind: Option<NodeKind>,
    pub selected: Option<bool>,
    pub status: Option<Status>,
}

#[derive(Clone, Debug, Serialize)]
pub struct NodeSummary {
    #[serde(with = "decimal")]
    pub id: NodeId,
    pub kind: NodeKind,
    pub name: TextPreview,
    pub category: &'static str,
    pub selected: bool,
    pub status: Status,
    pub incoming: usize,
    pub outgoing: usize,
    pub evaluated_ports: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct NodeDetail {
    pub summary: NodeSummary,
    pub position: [f32; 2],
    pub preview: bool,
    pub baked: bool,
    pub parameter_count: usize,
    pub declared_output_count: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct ParameterSummary {
    pub key: TextPreview,
    pub value: Option<f64>,
    pub default: Option<f64>,
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    pub integer: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Link<'a> {
    target: NodeId,
    input: &'a str,
    source: Endpoint,
}

#[derive(Clone, Debug, Serialize)]
pub struct Connection {
    pub from: Endpoint,
    #[serde(with = "decimal")]
    pub to: NodeId,
    pub input: TextPreview,
}

#[derive(Clone, Debug, Serialize)]
pub struct OutputSummary {
    pub endpoint: Endpoint,
    pub status: Status,
    pub branches: Option<usize>,
    pub items: Option<usize>,
}

#[derive(Clone, Debug, Serialize)]
pub struct BranchSummary {
    pub path: Vec<u32>,
    pub item_count: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct ItemSummary {
    pub reference: ShapeRef,
    pub kind: DataType,
    pub selected: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct ErrorSummary {
    pub endpoint: Endpoint,
    pub message: TextPreview,
    /// Only present if the host supplied the existing diagnostics report.
    pub classification: Option<&'static str>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Overview {
    pub revision: Revision,
    pub length_unit: &'static str,
    pub nodes: usize,
    pub connections: usize,
    pub evaluated_ports: usize,
    pub failed_ports: usize,
    pub selected_nodes: usize,
    pub selected_items: usize,
    pub evaluation_cancelled: bool,
    pub graph_error: Option<TextPreview>,
    pub diagnostic_complete: Option<bool>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CatalogEntry {
    pub kind: NodeKind,
    pub label: &'static str,
    pub category: &'static str,
    pub input_count: usize,
    pub outputs: Vec<multi_port::OutputPort>,
    pub safe_graph_api: bool,
}

/// Borrows the immutable document and evaluator output. Only metadata indexes
/// are built; geometry arrays are never cloned or serialized by listing APIs.
pub struct Snapshot<'a> {
    revision: Revision,
    graph: &'a Graph,
    nodes: BTreeMap<NodeId, &'a Node>,
    outputs: BTreeMap<Endpoint, &'a Result<Tree, String>>,
    links: Vec<Link<'a>>,
    incident: BTreeMap<NodeId, Vec<Link<'a>>>,
    selection: Selection,
    selected_nodes: BTreeSet<NodeId>,
    cancelled: bool,
    report: Option<&'a DiagnosticReport>,
    classes: BTreeMap<NodeId, &'static str>,
}

impl<'a> Snapshot<'a> {
    pub fn legacy(
        revision: Revision,
        graph: &'a Graph,
        evaluation: &'a Evaluation,
        selection: Selection,
    ) -> ReadResult<Self> {
        let outputs = evaluation
            .outputs
            .iter()
            .map(|(&id, result)| (Endpoint::primary(id), result))
            .collect();
        let links = graph
            .nodes
            .iter()
            .flat_map(|node| {
                node.inputs.iter().map(move |(input, &source)| Link {
                    target: node.id,
                    input,
                    source: Endpoint::primary(source),
                })
            })
            .collect();
        Self::build(
            revision,
            graph,
            outputs,
            links,
            selection,
            evaluation.cancelled,
        )
    }

    pub fn ports(
        revision: Revision,
        project: &'a PortProject,
        evaluation: &'a PortEvaluation,
        selection: Selection,
    ) -> ReadResult<Self> {
        let outputs = evaluation
            .outputs
            .iter()
            .map(|(&port, result)| (port.into(), result))
            .collect();
        let links = project
            .wires
            .iter()
            .map(|wire| Link {
                target: wire.to,
                input: &wire.input,
                source: wire.from.into(),
            })
            .collect();
        Self::build(
            revision,
            &project.project.graph,
            outputs,
            links,
            selection,
            evaluation.cancelled,
        )
    }

    fn build(
        revision: Revision,
        graph: &'a Graph,
        outputs: BTreeMap<Endpoint, &'a Result<Tree, String>>,
        mut links: Vec<Link<'a>>,
        selection: Selection,
        cancelled: bool,
    ) -> ReadResult<Self> {
        if revision.session.is_empty()
            || revision.session.len() > 64
            || !revision
                .session
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            return Err(ReadError::InvalidRevision);
        }
        let nodes: BTreeMap<_, _> = graph.nodes.iter().map(|node| (node.id, node)).collect();
        if nodes.len() != graph.nodes.len()
            || outputs.keys().any(|key| !nodes.contains_key(&key.node))
            || selection.nodes.iter().any(|id| !nodes.contains_key(id))
        {
            return Err(ReadError::InvalidSnapshot);
        }
        links.sort_unstable();
        let mut incident: BTreeMap<NodeId, Vec<Link<'a>>> = BTreeMap::new();
        for &link in &links {
            if !nodes.contains_key(&link.target) || !nodes.contains_key(&link.source.node) {
                return Err(ReadError::InvalidSnapshot);
            }
            incident.entry(link.target).or_default().push(link);
            if link.target != link.source.node {
                incident.entry(link.source.node).or_default().push(link);
            }
        }
        let mut selected_nodes = selection.nodes.clone();
        for address in &selection.items {
            let Some(Ok(tree)) = outputs.get(&address.endpoint).copied() else {
                return Err(ReadError::InvalidSnapshot);
            };
            if crate::data_tree::item(tree, &address.path, address.item).is_none() {
                return Err(ReadError::InvalidSnapshot);
            }
            selected_nodes.insert(address.endpoint.node);
        }
        Ok(Self {
            revision,
            graph,
            nodes,
            outputs,
            links,
            incident,
            selection,
            selected_nodes,
            cancelled,
            report: None,
            classes: BTreeMap::new(),
        })
    }

    /// The report MUST have been made for the same graph and evaluation revision.
    /// This never computes diagnostics or evaluates a graph itself.
    pub fn with_diagnostics(mut self, report: &'a DiagnosticReport) -> Self {
        for failure in &report.root_failures {
            self.classes.insert(failure.node.id, "root");
        }
        for failure in &report.blocked_nodes {
            self.classes.insert(failure.node.id, "blocked");
        }
        self.report = Some(report);
        self
    }

    pub fn revision(&self) -> &Revision {
        &self.revision
    }

    pub fn overview(&self) -> Overview {
        Overview {
            revision: self.revision.clone(),
            length_unit: "mm",
            nodes: self.nodes.len(),
            connections: self.links.len(),
            evaluated_ports: self.outputs.len(),
            failed_ports: self
                .outputs
                .values()
                .filter(|result| result.is_err())
                .count(),
            selected_nodes: self.selected_nodes.len(),
            selected_items: self.selection.items.len(),
            evaluation_cancelled: self.cancelled,
            graph_error: self
                .report
                .and_then(|r| r.graph_error.as_deref())
                .map(text_preview),
            diagnostic_complete: self.report.map(|r| r.summary.complete),
        }
    }

    fn output_range(
        &self,
        id: NodeId,
    ) -> impl Iterator<Item = (&Endpoint, &&'a Result<Tree, String>)> {
        self.outputs
            .range(Endpoint::primary(id)..=Endpoint::last(id))
    }

    fn node_status(&self, node: &Node) -> Status {
        if node.off {
            return Status::Disabled;
        }
        let mut available = false;
        for (_, result) in self.output_range(node.id) {
            if result.is_err() {
                return Status::Failed;
            }
            available = true;
        }
        if available {
            Status::Available
        } else {
            Status::NotEvaluated
        }
    }

    fn node_row(&self, node: &Node) -> NodeSummary {
        let (mut incoming, mut outgoing) = (0, 0);
        if let Some(links) = self.incident.get(&node.id) {
            for link in links {
                incoming += usize::from(link.target == node.id);
                outgoing += usize::from(link.source.node == node.id);
            }
        }
        NodeSummary {
            id: node.id,
            kind: node.kind,
            name: text_preview(&node.name),
            category: node.kind.spec().category,
            selected: self.selected_nodes.contains(&node.id),
            status: self.node_status(node),
            incoming,
            outgoing,
            evaluated_ports: self.output_range(node.id).count(),
        }
    }

    pub fn nodes(
        &self,
        request: &PageRequest,
        filter: &NodeFilter,
    ) -> ReadResult<Page<NodeSummary>> {
        validate_request(&self.revision, request)?;
        let query = normalize_query(filter.query.as_deref())?;
        let rows = self
            .nodes
            .values()
            .filter(|node| {
                filter.kind.is_none_or(|kind| kind == node.kind)
                    && filter
                        .selected
                        .is_none_or(|v| v == self.selected_nodes.contains(&node.id))
                    && filter
                        .status
                        .is_none_or(|status| status == self.node_status(node))
                    && matches_query(node.kind, &node.name, &query)
            })
            .map(|node| self.node_row(node));
        page(&self.revision, request, rows)
    }

    pub fn node_detail(&self, revision: &Revision, id: NodeId) -> ReadResult<NodeDetail> {
        if revision != &self.revision {
            return Err(ReadError::StaleRevision);
        }
        let node = self.nodes.get(&id).ok_or(ReadError::MissingNode)?;
        if node.position.iter().any(|v| !v.is_finite()) {
            return Err(ReadError::InvalidSnapshot);
        }
        Ok(NodeDetail {
            summary: self.node_row(node),
            position: node.position,
            preview: node.preview,
            baked: node.baked.is_some(),
            parameter_count: node.params.len(),
            declared_output_count: multi_port::declared_outputs(node.kind).len(),
        })
    }

    pub fn parameters(
        &self,
        request: &PageRequest,
        id: NodeId,
    ) -> ReadResult<Page<ParameterSummary>> {
        validate_request(&self.revision, request)?;
        let node = self.nodes.get(&id).ok_or(ReadError::MissingNode)?;
        let spec = node.kind.spec();
        let finite = |v: f64| v.is_finite().then_some(v);
        page(
            &self.revision,
            request,
            node.params.iter().map(|(key, value)| {
                let input = spec
                    .inputs
                    .iter()
                    .enumerate()
                    .find(|(_, input)| input.key == key.as_str());
                ParameterSummary {
                    key: text_preview(key),
                    value: finite(*value),
                    // Nested definition defaults are resolved, and required
                    // inputs expose no numeric default, exactly as evaluation.
                    default: input
                        .and_then(|(index, input)| {
                            crate::cluster::input_default(self.graph, node, index, input)
                        })
                        .and_then(finite),
                    minimum: input.and_then(|(_, input)| finite(input.min)),
                    maximum: input.and_then(|(_, input)| finite(input.max)),
                    integer: input.map(|(_, input)| input.integer),
                }
            }),
        )
    }

    pub fn catalog(
        &self,
        request: &PageRequest,
        query: Option<&str>,
        safe_only: bool,
    ) -> ReadResult<Page<CatalogEntry>> {
        validate_request(&self.revision, request)?;
        let query = normalize_query(query)?;
        let rows = NodeKind::all().iter().copied().filter_map(|kind| {
            let spec = kind.spec();
            let safe = crate::graph_api::permitted(kind);
            if (safe_only && !safe) || !matches_query(kind, spec.label, &query) {
                return None;
            }
            Some(CatalogEntry {
                kind,
                label: spec.label,
                category: spec.category,
                input_count: spec.inputs.len(),
                outputs: multi_port::declared_outputs(kind),
                safe_graph_api: safe,
            })
        });
        page(&self.revision, request, rows)
    }

    pub fn connections(
        &self,
        request: &PageRequest,
        node: Option<NodeId>,
    ) -> ReadResult<Page<Connection>> {
        validate_request(&self.revision, request)?;
        if node.is_some_and(|id| !self.nodes.contains_key(&id)) {
            return Err(ReadError::MissingNode);
        }
        let links = match node {
            Some(id) => self.incident.get(&id).map_or(&[][..], Vec::as_slice),
            None => self.links.as_slice(),
        };
        page(
            &self.revision,
            request,
            links.iter().map(|link| Connection {
                from: link.source,
                to: link.target,
                input: text_preview(link.input),
            }),
        )
    }

    pub fn outputs(&self, request: &PageRequest, node: NodeId) -> ReadResult<Page<OutputSummary>> {
        validate_request(&self.revision, request)?;
        let node = self.nodes.get(&node).ok_or(ReadError::MissingNode)?;
        // Include declared ports even when not requested or evaluated. Include
        // actual extra endpoints as well, without inventing values for either.
        let mut endpoints: BTreeSet<Endpoint> = multi_port::declared_outputs(node.kind)
            .iter()
            .map(|port| Endpoint {
                node: node.id,
                port: port.id,
            })
            .collect();
        endpoints.extend(self.output_range(node.id).map(|(&port, _)| port));
        page(
            &self.revision,
            request,
            endpoints.into_iter().map(|endpoint| {
                let output = self.outputs.get(&endpoint).copied();
                let tree = output.and_then(|result| result.as_ref().ok());
                OutputSummary {
                    endpoint,
                    status: if node.off {
                        Status::Disabled
                    } else {
                        match output {
                            Some(Ok(_)) => Status::Available,
                            Some(Err(_)) => Status::Failed,
                            None => Status::NotEvaluated,
                        }
                    },
                    branches: tree.map(|tree| tree.branches.len()),
                    items: tree.map(Tree::item_count),
                }
            }),
        )
    }

    fn tree(&self, endpoint: Endpoint) -> ReadResult<&'a Tree> {
        if !self.nodes.contains_key(&endpoint.node) {
            return Err(ReadError::MissingNode);
        }
        match self.outputs.get(&endpoint).copied() {
            Some(Ok(tree)) => Ok(tree),
            Some(Err(_)) => Err(ReadError::FailedOutput),
            None => Err(ReadError::MissingOutput),
        }
    }

    pub fn branches(
        &self,
        request: &PageRequest,
        endpoint: Endpoint,
    ) -> ReadResult<Page<BranchSummary>> {
        validate_request(&self.revision, request)?;
        let tree = self.tree(endpoint)?;
        page(
            &self.revision,
            request,
            tree.branches.iter().map(|(path, items)| BranchSummary {
                path: path.clone(),
                item_count: items.len(),
            }),
        )
    }

    pub fn items(
        &self,
        request: &PageRequest,
        endpoint: Endpoint,
        path: &[u32],
        kind: Option<DataType>,
    ) -> ReadResult<Page<ItemSummary>> {
        validate_request(&self.revision, request)?;
        crate::data_tree::validate_path(path).map_err(|_| ReadError::InvalidQuery)?;
        let items =
            crate::data_tree::branch(self.tree(endpoint)?, path).ok_or(ReadError::MissingBranch)?;
        page(
            &self.revision,
            request,
            items
                .iter()
                .enumerate()
                .filter(|(_, value)| kind.is_none_or(|kind| kind == value.kind()))
                .map(|(item, value)| {
                    let address = ItemAddress {
                        endpoint,
                        path: path.to_vec(),
                        item,
                    };
                    ItemSummary {
                        selected: self.selection.items.contains(&address),
                        reference: ShapeRef {
                            revision: self.revision.clone(),
                            address,
                        },
                        kind: value.kind(),
                    }
                }),
        )
    }

    pub fn selected_items(&self, request: &PageRequest) -> ReadResult<Page<ItemSummary>> {
        page(
            &self.revision,
            request,
            self.selection.items.iter().filter_map(|address| {
                let value = crate::data_tree::item(
                    self.tree(address.endpoint).ok()?,
                    &address.path,
                    address.item,
                )?;
                Some(ItemSummary {
                    reference: ShapeRef {
                        revision: self.revision.clone(),
                        address: address.clone(),
                    },
                    kind: value.kind(),
                    selected: true,
                })
            }),
        )
    }

    fn has_structural_error(&self) -> bool {
        self.report
            .is_some_and(|report| report.graph_error.is_some())
    }

    fn has_failed_output(&self, id: NodeId) -> bool {
        self.output_range(id).any(|(_, result)| result.is_err())
    }

    fn check_previous(&self, previous: &Self) -> ReadResult<()> {
        if self.revision.session != previous.revision.session
            || previous.revision.sequence >= self.revision.sequence
        {
            return Err(ReadError::StaleRevision);
        }
        Ok(())
    }

    pub fn errors(
        &self,
        request: &PageRequest,
        previous: Option<&Self>,
    ) -> ReadResult<Page<ErrorSummary>> {
        validate_request(&self.revision, request)?;
        if let Some(previous) = previous {
            self.check_previous(previous)?;
        }
        let structural = self.has_structural_error();
        let rows = self.outputs.iter().filter_map(|(&endpoint, result)| {
            // Structural validation errors are exposed once in overview().
            if structural {
                return None;
            }
            let Err(message) = result else { return None };
            if previous.is_some_and(|old| {
                matches!(old.outputs.get(&endpoint).copied(), Some(Err(old_message)) if old_message == message)
                    && old.classes.get(&endpoint.node) == self.classes.get(&endpoint.node)
                    && !old.has_structural_error()
            }) {
                return None;
            }
            Some(ErrorSummary {
                endpoint,
                message: text_preview(message),
                classification: self.classes.get(&endpoint.node).copied(),
            })
        });
        page(&self.revision, request, rows)
    }

    fn resolve(&self, reference: &ShapeRef) -> ReadResult<&'a Value> {
        if reference.revision != self.revision {
            return Err(ReadError::StaleRevision);
        }
        let address = &reference.address;
        crate::data_tree::validate_path(&address.path).map_err(|_| ReadError::InvalidQuery)?;
        let items = crate::data_tree::branch(self.tree(address.endpoint)?, &address.path)
            .ok_or(ReadError::MissingBranch)?;
        items.get(address.item).ok_or(ReadError::MissingItem)
    }

    pub fn shape(
        &self,
        reference: &ShapeRef,
        measurements: bool,
        stop: &dyn Fn() -> bool,
    ) -> ReadResult<ShapeSummary> {
        let value = self.resolve(reference)?;
        if stop() {
            return Err(ReadError::Cancelled);
        }
        let mut result = ShapeSummary::new(reference.clone(), value.kind());
        result.selected = self.selection.items.contains(&reference.address);
        inspect_shape(value, measurements, stop, &mut result);
        if stop() {
            return Err(ReadError::Cancelled);
        }
        if json_size(&result)? > MAX_PAGE_BYTES {
            return Err(ReadError::ResponseLimit);
        }
        Ok(result)
    }

    pub fn topology(
        &self,
        request: &PageRequest,
        reference: &ShapeRef,
        kind: TopologyKind,
        stop: &dyn Fn() -> bool,
    ) -> ReadResult<Page<TopologyEntry>> {
        self.topology_filtered(request, reference, kind, &TopologyFilter::default(), stop)
    }

    /// Search the existing revision-local topology rows without returning geometry arrays.
    /// Offsets refer to matching rows, and each row retains its original index.
    pub fn topology_filtered(
        &self,
        request: &PageRequest,
        reference: &ShapeRef,
        kind: TopologyKind,
        filter: &TopologyFilter,
        stop: &dyn Fn() -> bool,
    ) -> ReadResult<Page<TopologyEntry>> {
        validate_request(&self.revision, request)?;
        let value = self.resolve(reference)?;
        filter.validate()?;
        if stop() {
            return Err(ReadError::Cancelled);
        }
        let result = topology_page(&self.revision, request, value, kind, filter, stop);
        if stop() {
            Err(ReadError::Cancelled)
        } else {
            result
        }
    }

    fn output_changed(&self, previous: &Self, id: NodeId) -> bool {
        let mut before = previous.output_range(id);
        let mut after = self.output_range(id);
        loop {
            match (before.next(), after.next()) {
                (None, None) => return false,
                (Some((a, av)), Some((b, bv))) if a == b && same_output(av, bv) => {}
                _ => return true,
            }
        }
    }

    /// Conservative synchronization: opaque geometry is compared by shared
    /// allocation identity, never by tessellation equality or serialized content.
    /// Recomputed but equal geometry may be reported as changed (safe false positive).
    pub fn delta(&self, previous: &Self, request: &PageRequest) -> ReadResult<Page<DeltaEntry>> {
        validate_request(&self.revision, request)?;
        self.check_previous(previous)?;
        let ids: BTreeSet<_> = self
            .nodes
            .keys()
            .chain(previous.nodes.keys())
            .copied()
            .collect();
        let clusters_changed = self.graph.clusters != previous.graph.clusters;
        let structural_changed = self.has_structural_error() != previous.has_structural_error();
        let selected_items_changed: BTreeSet<_> = self
            .selection
            .items
            .symmetric_difference(&previous.selection.items)
            .map(|address| address.endpoint.node)
            .collect();
        let rows = ids.into_iter().filter_map(|id| {
            let (change, definition, connections, outputs, selection, diagnostics) =
                match (previous.nodes.get(&id), self.nodes.get(&id)) {
                    (None, Some(_)) => (Change::Added, true, true, true, true, true),
                    (Some(_), None) => (Change::Removed, true, true, true, true, true),
                    (Some(old), Some(new)) => {
                        let definition =
                            node_changed(old, new) || (clusters_changed && new.cluster.is_some());
                        let connections = self.incident.get(&id) != previous.incident.get(&id);
                        let outputs = self.output_changed(previous, id);
                        let selection = self.selection.nodes.contains(&id)
                            != previous.selection.nodes.contains(&id)
                            || selected_items_changed.contains(&id);
                        // A structural report hides per-port errors. Invalidate
                        // those rows when its presence changes, even if outputs
                        // and classification are identical. Disabled nodes may
                        // also carry errors in a supplied evaluation snapshot.
                        let diagnostics = self.classes.get(&id) != previous.classes.get(&id)
                            || ((outputs || structural_changed)
                                && (self.has_failed_output(id) || previous.has_failed_output(id)));
                        if !(definition || connections || outputs || selection || diagnostics) {
                            return None;
                        }
                        (
                            Change::Changed,
                            definition,
                            connections,
                            outputs,
                            selection,
                            diagnostics,
                        )
                    }
                    (None, None) => return None,
                };
            Some(DeltaEntry {
                id,
                change,
                definition,
                connections,
                outputs,
                selection,
                diagnostics,
            })
        });
        page(&self.revision, request, rows)
    }
}

fn normalize_query(query: Option<&str>) -> ReadResult<String> {
    let query = query.unwrap_or_default();
    if query.len() > MAX_QUERY_BYTES {
        return Err(ReadError::InvalidQuery);
    }
    Ok(query.to_lowercase())
}

fn matches_query(kind: NodeKind, name: &str, query: &str) -> bool {
    let spec = kind.spec();
    query.is_empty()
        || name.to_lowercase().contains(query)
        || spec.label.to_lowercase().contains(query)
        || spec.category.to_lowercase().contains(query)
        || spec.keywords.to_lowercase().contains(query)
}

fn node_changed(a: &Node, b: &Node) -> bool {
    a.kind != b.kind
        || a.name != b.name
        || !a.position.iter().map(|v| v.to_bits()).eq(b.position.iter().map(|v| v.to_bits()))
        || !a.params.iter().map(|(k, v)| (k, v.to_bits()))
            .eq(b.params.iter().map(|(k, v)| (k, v.to_bits())))
        || a.preview != b.preview
        || a.off != b.off
        || a.cluster != b.cluster
        || a.script != b.script
        // Baked JSON may be enormous and floating point equality is insufficient.
        || a.baked.is_some()
        || b.baked.is_some()
}

fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.to_bits() == b.to_bits(),
        (Value::Point(a), Value::Point(b)) => a
            .iter()
            .map(|v| v.to_bits())
            .eq(b.iter().map(|v| v.to_bits())),
        (Value::Curve(a), Value::Curve(b)) => Arc::ptr_eq(a, b),
        (Value::Mesh(a), Value::Mesh(b)) => Arc::ptr_eq(a, b),
        (Value::Surface(a), Value::Surface(b)) => Arc::ptr_eq(a, b),
        (Value::Solid(a), Value::Solid(b)) => Arc::ptr_eq(a, b),
        (Value::Brep(a), Value::Brep(b)) => Arc::ptr_eq(a, b),
        (Value::Cage(a), Value::Cage(b)) => Arc::ptr_eq(a, b),
        (Value::Gcode(a), Value::Gcode(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

fn same_output(a: &Result<Tree, String>, b: &Result<Tree, String>) -> bool {
    match (a, b) {
        (Err(a), Err(b)) => a == b,
        (Ok(a), Ok(b)) => {
            a.branches.len() == b.branches.len()
                && a.branches
                    .iter()
                    .zip(&b.branches)
                    .all(|((ap, av), (bp, bv))| {
                        ap == bp
                            && av.len() == bv.len()
                            && av.iter().zip(bv).all(|(a, b)| same_value(a, b))
                    })
        }
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Added,
    Removed,
    Changed,
}

#[derive(Clone, Debug, Serialize)]
pub struct DeltaEntry {
    #[serde(with = "decimal")]
    pub id: NodeId,
    pub change: Change,
    pub definition: bool,
    pub connections: bool,
    pub outputs: bool,
    pub selection: bool,
    pub diagnostics: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    Exact,
    Approximate,
    Unknown,
}

#[derive(Clone, Debug, Serialize)]
pub struct Measurement<T> {
    pub value: Option<T>,
    pub quality: Quality,
    pub source: &'static str,
}

impl<T> Measurement<T> {
    fn known(value: T, quality: Quality, source: &'static str) -> Self {
        Self {
            value: Some(value),
            quality,
            source,
        }
    }

    fn unknown(source: &'static str) -> Self {
        Self {
            value: None,
            quality: Quality::Unknown,
            source,
        }
    }
}

fn finite_scalar(value: f64, quality: Quality, source: &'static str) -> Measurement<f64> {
    if value.is_finite() {
        Measurement::known(value, quality, source)
    } else {
        Measurement::unknown("nonfinite_result")
    }
}

fn finite_point(value: [f64; 3], quality: Quality, source: &'static str) -> Measurement<[f64; 3]> {
    if value.iter().all(|v| v.is_finite()) {
        Measurement::known(value, quality, source)
    } else {
        Measurement::unknown("nonfinite_result")
    }
}

fn xyz(value: Vec3) -> [f64; 3] {
    [value.x, value.y, value.z]
}

fn bounds(
    points: &[[f64; 3]],
    quality: Quality,
    source: &'static str,
) -> Measurement<[[f64; 3]; 2]> {
    if points.is_empty() || points.iter().flatten().any(|v| !v.is_finite()) {
        return Measurement::unknown("empty_or_nonfinite_points");
    }
    let bbox: Aabb3 = points
        .iter()
        .copied()
        .map(crate::kernel_bridge::v3)
        .collect();
    Measurement::known([xyz(bbox.min), xyz(bbox.max)], quality, source)
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct TopologySummary {
    pub vertices: Option<usize>,
    pub edges: Option<usize>,
    pub faces: Option<usize>,
    pub shells: Option<usize>,
    pub closed: Option<bool>,
    pub open_edges: Option<usize>,
    pub non_manifold_edges: Option<usize>,
    pub non_manifold_vertices: Option<usize>,
    pub inconsistent_edges: Option<usize>,
    pub degenerate_faces: Option<usize>,
    pub duplicate_faces: Option<usize>,
    pub source: Option<&'static str>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ShapeSummary {
    pub reference: ShapeRef,
    pub kind: DataType,
    pub selected: bool,
    pub length_unit: &'static str,
    pub area_unit: &'static str,
    pub volume_unit: &'static str,
    pub bounds: Measurement<[[f64; 3]; 2]>,
    pub area: Measurement<f64>,
    pub volume: Measurement<f64>,
    pub centroid: Measurement<[f64; 3]>,
    pub number: Option<f64>,
    pub display_vertices: Option<usize>,
    pub display_triangles: Option<usize>,
    pub topology: TopologySummary,
    pub analysis_error: Option<TextPreview>,
}

impl ShapeSummary {
    fn new(reference: ShapeRef, kind: DataType) -> Self {
        Self {
            reference,
            kind,
            selected: false,
            length_unit: "mm",
            area_unit: "mm2",
            volume_unit: "mm3",
            bounds: Measurement::unknown("not_available"),
            area: Measurement::unknown("not_measured"),
            volume: Measurement::unknown("not_measured"),
            centroid: Measurement::unknown("not_measured"),
            number: None,
            display_vertices: None,
            display_triangles: None,
            topology: TopologySummary::default(),
            analysis_error: None,
        }
    }

    fn preview(&mut self, mesh: &Mesh, quality: Quality, source: &'static str) {
        self.display_vertices = Some(mesh.vertices.len());
        self.display_triangles = Some(mesh.triangles.len());
        self.bounds = bounds(&mesh.vertices, quality, source);
    }
}

fn inspect_shape(value: &Value, detailed: bool, stop: &dyn Fn() -> bool, out: &mut ShapeSummary) {
    use Quality::{Approximate, Exact};
    match value {
        Value::Number(number) => out.number = number.is_finite().then_some(*number),
        Value::Point(point) => {
            out.bounds = bounds(std::slice::from_ref(point), Exact, "point_tuple");
            out.centroid = finite_point(*point, Exact, "point_tuple");
        }
        Value::Curve(curve) => {
            let quality = if curve.geometry.is_some() {
                Approximate
            } else {
                Exact
            };
            out.bounds = bounds(&curve.points, quality, "curve_display_samples");
            out.display_vertices = Some(curve.points.len());
            out.topology.source = Some("curve");
            out.topology.closed = Some(curve.closed);
        }
        Value::Mesh(mesh) => {
            out.preview(mesh, Exact, "indexed_mesh_vertices");
            out.topology.vertices = Some(mesh.vertices.len());
            out.topology.faces = Some(mesh.triangles.len());
            out.topology.source = Some("indexed_triangle_mesh");
            if detailed {
                inspect_mesh(value, mesh, stop, out);
            }
        }
        Value::Surface(surface) => {
            out.preview(surface.preview(), Approximate, "surface_display_mesh");
            if detailed {
                match surface.geometry().area(32, stop) {
                    Ok(area) => {
                        let quality = if surface.geometry().name() == "NURBS" {
                            Approximate
                        } else {
                            Exact
                        };
                        out.area = finite_scalar(area, quality, "surface_area_api");
                    }
                    Err(message) => out.analysis_error = Some(text_preview(&message)),
                }
            }
        }
        Value::Solid(solid) => {
            out.preview(solid.preview(), Exact, "axis_aligned_box");
            out.topology = TopologySummary {
                vertices: Some(solid.brep().vertices().len()),
                edges: Some(solid.brep().edges().len()),
                faces: Some(solid.brep().shell().faces().len()),
                shells: Some(1),
                closed: Some(true),
                source: Some("legacy_exact_box"),
                ..TopologySummary::default()
            };
            if detailed {
                out.area = finite_scalar(solid.area(), Exact, "box_formula");
                out.volume = finite_scalar(solid.volume(), Exact, "box_formula");
                if let Some([lo, hi]) = out.bounds.value {
                    out.centroid = finite_point(
                        std::array::from_fn(|i| lo[i].midpoint(hi[i])),
                        Exact,
                        "box_center",
                    );
                }
            }
        }
        Value::Brep(brep) => {
            out.preview(brep.preview(), Approximate, "brep_display_mesh");
            let body = brep.body();
            match solidcraft_kernel::guard("AI topology counts", || {
                Ok((
                    body.vertex_count(),
                    body.edge_count(),
                    body.face_count(),
                    body.shell_count(),
                ))
            }) {
                Ok((vertices, edges, faces, shells)) => {
                    out.topology = TopologySummary {
                        vertices: Some(vertices),
                        edges: Some(edges),
                        faces: Some(faces),
                        shells: Some(shells),
                        closed: Some(brep.is_closed()),
                        source: Some("kernel_raw_topology_counts"),
                        ..TopologySummary::default()
                    };
                }
                Err(_) => out.analysis_error = Some(text_preview("kernel topology unavailable")),
            }
            if detailed && !stop() {
                match solidcraft_kernel::guard("AI mass properties", || {
                    solidcraft_kernel::measure_mass(body)
                }) {
                    Ok(measure) => {
                        out.area = finite_scalar(measure.area, Approximate, "kernel_mass_measure");
                        if brep.is_closed() {
                            out.volume = finite_scalar(
                                measure.volume.abs(),
                                Approximate,
                                "kernel_mass_measure",
                            );
                            if measure.volume.is_finite() && measure.volume.abs() > 0.0 {
                                out.centroid = finite_point(
                                    xyz(measure.centroid),
                                    Approximate,
                                    "kernel_mass_measure",
                                );
                            }
                        } else {
                            out.volume = Measurement::unknown("not_closed");
                            out.centroid = Measurement::unknown("not_closed");
                        }
                    }
                    Err(_) => {
                        out.analysis_error =
                            Some(text_preview("kernel mass measurement unavailable"))
                    }
                }
            }
        }
        Value::Cage(cage) => {
            out.preview(cage.preview(), Approximate, "cage_display_mesh");
            out.topology.vertices = Some(cage.vertices().len());
            out.topology.faces = Some(cage.faces().len());
            out.topology.source = Some("control_cage");
        }
        Value::Gcode(_) | Value::Plane(_) | Value::Path(_) | Value::Null | Value::Text(_) => {}
    }
}

fn inspect_mesh(value: &Value, mesh: &Mesh, stop: &dyn Fn() -> bool, out: &mut ShapeSummary) {
    if let Err(message) = crate::mesh_tools::raw_check(mesh, stop) {
        out.analysis_error = Some(text_preview(&message));
        return;
    }
    let stats = match crate::persistence::mesh_stats(&[Tree::single(value.clone())]) {
        Ok(stats) => stats,
        Err(message) => {
            out.analysis_error = Some(text_preview(&message));
            return;
        }
    };
    if stop() {
        return;
    }
    out.topology = TopologySummary {
        vertices: Some(stats.vertices),
        faces: Some(stats.triangles),
        closed: Some(stats.is_closed()),
        open_edges: Some(stats.open_edges),
        non_manifold_edges: Some(stats.non_manifold_edges),
        non_manifold_vertices: Some(stats.non_manifold_vertices),
        inconsistent_edges: Some(stats.inconsistent_edges),
        degenerate_faces: Some(stats.degenerate_triangles),
        duplicate_faces: Some(stats.duplicate_faces),
        source: Some("mesh_export_welded_topology"),
        ..TopologySummary::default()
    };
    // Use the existing kernel mesh measurement; only the explicit measurement
    // path builds this bounded adapter, never the listing or summary path.
    let kernel = solidcraft_geom::Mesh {
        positions: mesh
            .vertices
            .iter()
            .copied()
            .map(crate::kernel_bridge::v3)
            .collect(),
        triangles: mesh.triangles.clone(),
        ..solidcraft_geom::Mesh::default()
    };
    out.area = finite_scalar(kernel.measure().area, Quality::Exact, "triangle_area");
    if stats.is_closed() {
        out.volume = finite_scalar(
            stats.signed_volume_mm3.abs(),
            Quality::Approximate,
            "welded_mesh_signed_volume",
        );
        if let Some(mass) = kernel.mass_properties() {
            out.centroid = finite_point(
                xyz(mass.centroid),
                Quality::Approximate,
                "indexed_mesh_mass_properties",
            );
        }
    } else {
        out.volume = Measurement::unknown("not_closed");
        out.centroid = Measurement::unknown("not_closed");
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TopologyKind {
    Face,
    Edge,
    Vertex,
}

/// Inclusive bounds on existing topology metadata. Missing measurements or
/// centers never match a corresponding predicate; they are not numeric zeroes.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TopologyFilter {
    pub min_index: Option<usize>,
    pub max_index: Option<usize>,
    /// Face area (mm2) or edge length (mm).
    pub min_measure: Option<f64>,
    pub max_measure: Option<f64>,
    /// Inclusive bounds on the reported center or vertex position.
    pub center_bounds: Option<[[f64; 3]; 2]>,
}

impl TopologyFilter {
    fn validate(&self) -> ReadResult<()> {
        if self
            .min_index
            .zip(self.max_index)
            .is_some_and(|(lo, hi)| lo > hi)
            || [self.min_measure, self.max_measure]
                .into_iter()
                .flatten()
                .any(|value| !value.is_finite() || value < 0.0)
            || self
                .min_measure
                .zip(self.max_measure)
                .is_some_and(|(lo, hi)| lo > hi)
            || self.center_bounds.is_some_and(|[lo, hi]| {
                (0..3).any(|i| !lo[i].is_finite() || !hi[i].is_finite() || lo[i] > hi[i])
            })
        {
            return Err(ReadError::InvalidQuery);
        }
        Ok(())
    }

    fn matches(&self, kind: TopologyKind, row: &TopologyEntry) -> bool {
        if self.min_index.is_some_and(|lo| row.index < lo)
            || self.max_index.is_some_and(|hi| row.index > hi)
        {
            return false;
        }
        if self.min_measure.is_some() || self.max_measure.is_some() {
            let measurement = match kind {
                TopologyKind::Face => &row.area,
                TopologyKind::Edge => &row.length,
                TopologyKind::Vertex => return false,
            };
            let Some(value) = measurement.value else {
                return false;
            };
            if self.min_measure.is_some_and(|lo| value < lo)
                || self.max_measure.is_some_and(|hi| value > hi)
            {
                return false;
            }
        }
        if let Some([lo, hi]) = self.center_bounds {
            return row
                .center
                .value
                .is_some_and(|center| (0..3).all(|i| lo[i] <= center[i] && center[i] <= hi[i]));
        }
        true
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct TopologyEntry {
    pub index: usize,
    pub source: &'static str,
    pub vertices: Vec<usize>,
    pub vertex_count: usize,
    pub incident_faces: Vec<usize>,
    pub incident_face_count: Option<usize>,
    pub area: Measurement<f64>,
    pub length: Measurement<f64>,
    pub center: Measurement<[f64; 3]>,
}

impl TopologyEntry {
    fn vertex(index: usize, source: &'static str, position: [f64; 3]) -> Self {
        let mut row = Self::new(index, source, std::iter::once(index));
        row.center = finite_point(position, Quality::Exact, source);
        row
    }

    fn new(index: usize, source: &'static str, vertices: impl Iterator<Item = usize>) -> Self {
        let mut first = Vec::new();
        let mut count = 0;
        for vertex in vertices {
            if first.len() < 16 {
                first.push(vertex);
            }
            count += 1;
        }
        Self {
            index,
            source,
            vertices: first,
            vertex_count: count,
            incident_faces: Vec::new(),
            incident_face_count: None,
            area: Measurement::unknown("not_available"),
            length: Measurement::unknown("not_available"),
            center: Measurement::unknown("not_available"),
        }
    }
}

fn topology_rows(
    revision: &Revision,
    request: &PageRequest,
    kind: TopologyKind,
    filter: &TopologyFilter,
    rows: impl Iterator<Item = TopologyEntry>,
) -> ReadResult<Page<TopologyEntry>> {
    page(
        revision,
        request,
        rows.filter(|row| filter.matches(kind, row)),
    )
}

fn topology_page(
    revision: &Revision,
    request: &PageRequest,
    value: &Value,
    kind: TopologyKind,
    filter: &TopologyFilter,
    stop: &dyn Fn() -> bool,
) -> ReadResult<Page<TopologyEntry>> {
    use Quality::Approximate;
    match value {
        Value::Mesh(mesh) => {
            crate::mesh_tools::raw_check(mesh, stop).map_err(|_| ReadError::AnalysisFailed)?;
            match kind {
                TopologyKind::Vertex => topology_rows(
                    revision,
                    request,
                    kind,
                    filter,
                    mesh.vertices
                        .iter()
                        .copied()
                        .enumerate()
                        .map(|(i, p)| TopologyEntry::vertex(i, "indexed_mesh_vertex", p)),
                ),
                TopologyKind::Face => topology_rows(
                    revision,
                    request,
                    kind,
                    filter,
                    mesh.triangles.iter().enumerate().map(|(i, tri)| {
                        TopologyEntry::new(i, "indexed_mesh_face", tri.iter().map(|&v| v as usize))
                    }),
                ),
                TopologyKind::Edge => {
                    let edges = crate::mesh_tools::edge_map(&mesh.triangles, stop)
                        .map_err(|_| ReadError::AnalysisFailed)?;
                    topology_rows(
                        revision,
                        request,
                        kind,
                        filter,
                        edges.into_iter().enumerate().map(|(i, ((a, b), uses))| {
                            let mut row = TopologyEntry::new(
                                i,
                                "indexed_mesh_edge",
                                [a as usize, b as usize].into_iter(),
                            );
                            row.incident_face_count = Some(uses.len());
                            row.incident_faces =
                                uses.iter().take(16).map(|usage| usage.face).collect();
                            row
                        }),
                    )
                }
            }
        }
        Value::Solid(solid) => match kind {
            TopologyKind::Vertex => topology_rows(
                revision,
                request,
                kind,
                filter,
                solid
                    .brep()
                    .vertices()
                    .iter()
                    .enumerate()
                    .map(|(i, v)| TopologyEntry::vertex(i, "legacy_box_vertex", v.position)),
            ),
            TopologyKind::Face => topology_rows(
                revision,
                request,
                kind,
                filter,
                solid
                    .brep()
                    .shell()
                    .faces()
                    .iter()
                    .enumerate()
                    .map(|(i, face)| {
                        TopologyEntry::new(i, "legacy_box_face", face.vertices.into_iter())
                    }),
            ),
            TopologyKind::Edge => topology_rows(
                revision,
                request,
                kind,
                filter,
                solid.brep().edges().iter().enumerate().map(|(i, edge)| {
                    TopologyEntry::new(i, "legacy_box_edge", edge.vertices.into_iter())
                }),
            ),
        },
        Value::Cage(cage) => match kind {
            TopologyKind::Vertex => topology_rows(
                revision,
                request,
                kind,
                filter,
                cage.vertices()
                    .iter()
                    .copied()
                    .enumerate()
                    .map(|(i, p)| TopologyEntry::vertex(i, "control_cage_vertex", p)),
            ),
            TopologyKind::Face => topology_rows(
                revision,
                request,
                kind,
                filter,
                cage.faces().iter().enumerate().map(|(i, face)| {
                    TopologyEntry::new(i, "control_cage_face", face.iter().map(|&v| v as usize))
                }),
            ),
            TopologyKind::Edge => topology_rows(
                revision,
                request,
                kind,
                filter,
                cage.edges().into_iter().enumerate().map(|(i, (a, b))| {
                    TopologyEntry::new(i, "control_cage_edge", [a as usize, b as usize].into_iter())
                }),
            ),
        },
        Value::Brep(brep) => match kind {
            TopologyKind::Vertex => {
                // Native topology, not display tessellation or coordinate welding.
                let vertices = solidcraft_kernel::guard("AI vertices", || {
                    solidcraft_kernel::nodes_topology::vertices(
                        brep.body(),
                        crate::model::MAX_VERTICES,
                    )
                })
                .map_err(|_| ReadError::AnalysisFailed)?;
                topology_rows(
                    revision,
                    request,
                    kind,
                    filter,
                    vertices
                        .into_iter()
                        .enumerate()
                        .map(|(i, p)| TopologyEntry::vertex(i, "kernel_native_vertex", xyz(p))),
                )
            }
            TopologyKind::Face => {
                let faces = solidcraft_kernel::guard("AI faces", || brep.body().faces(0.01))
                    .map_err(|_| ReadError::AnalysisFailed)?;
                topology_rows(
                    revision,
                    request,
                    kind,
                    filter,
                    faces.into_iter().map(|face| {
                        let mut row = TopologyEntry::new(
                            face.index,
                            "kernel_face_samples_0.01mm",
                            std::iter::empty(),
                        );
                        if face.area.is_finite() && face.area > 0.0 {
                            row.area = finite_scalar(face.area, Approximate, "kernel_face_samples");
                            row.center = finite_point(
                                xyz(face.centroid),
                                Approximate,
                                "kernel_face_samples",
                            );
                        }
                        row
                    }),
                )
            }
            TopologyKind::Edge => {
                let edges = solidcraft_kernel::guard("AI edges", || brep.body().edges(0.01))
                    .map_err(|_| ReadError::AnalysisFailed)?;
                topology_rows(
                    revision,
                    request,
                    kind,
                    filter,
                    edges.into_iter().map(|edge| {
                        let mut row = TopologyEntry::new(
                            edge.index,
                            "kernel_edge_samples_0.01mm",
                            std::iter::empty(),
                        );
                        if edge.length.is_finite() && edge.length > 0.0 {
                            row.length =
                                finite_scalar(edge.length, Approximate, "kernel_edge_samples");
                            row.center =
                                finite_point(xyz(edge.mid), Approximate, "kernel_edge_samples");
                        }
                        row
                    }),
                )
            }
        },
        _ => Err(ReadError::UnsupportedTopology),
    }
}
