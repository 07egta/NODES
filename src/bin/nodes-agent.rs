//! Dual-era local stdio MCP endpoint for an isolated CAD workspace.
//! Local MCP 2026-07-28 transaction endpoint for an isolated CAD workspace.
//! The operator, not the model, selects the project and launch permissions.
use nodes::engine::Evaluation;
use nodes::graph_api;
use nodes::model::{Graph, Mesh, NodeId, Value as CadValue};
use nodes::persistence::Project;
use nodes::stl_export;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{self, BufRead, Read, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const VERSION: &str = "2026-07-28";
const LEGACY_VERSION: &str = "2025-11-25";
const LEGACY_STRUCTURED_VERSION: &str = "2025-06-18";
const SUPPORTED: [&str; 3] = [VERSION, LEGACY_VERSION, LEGACY_STRUCTURED_VERSION];
const RUNNING: u8 = 0;
const CANCELLED: u8 = 1;
const COMPLETED: u8 = 2;
const MAX_LINE: usize = 1024 * 1024;
const MAX_RESPONSE: usize = 1024 * 1024;
const MAX_NODES: usize = 512;
const MAX_EDITS: usize = 128;
const PAGE: usize = 16;
const MAX_RETAINED_WEIGHT: usize = 2_000_000;
const MAX_EXPORT_ITEMS: usize = 2_000;
const MAX_EXPORT_BYTES: usize = 128 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Default)]
struct Permissions {
    edit: bool,
    export: bool,
}

struct Budget {
    start: Instant,
    cancelled: Arc<AtomicU8>,
}

impl Budget {
    fn new() -> Self {
        Self {
            start: Instant::now(),
            cancelled: Arc::new(AtomicU8::new(RUNNING)),
        }
    }

    fn stopped(&self) -> bool {
        self.cancelled.load(Ordering::Acquire) == CANCELLED || self.start.elapsed() >= TIMEOUT
    }

    fn commit(&self) -> Result<(), String> {
        self.check()?;
        self.cancelled
            .compare_exchange(RUNNING, COMPLETED, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| ())
            .map_err(|_| "cancelled before commit".into())
    }

    fn check(&self) -> Result<(), String> {
        if self.cancelled.load(Ordering::Acquire) == CANCELLED {
            Err("cancelled".into())
        } else if self.start.elapsed() >= TIMEOUT {
            Err("cooperative timeout".into())
        } else {
            Ok(())
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogPage {
    #[serde(default)]
    offset: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmptyArgs {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Revision {
    project: String,
    revision: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GraphPage {
    project: String,
    revision: u64,
    #[serde(default)]
    offset: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeArg {
    project: String,
    revision: u64,
    node: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditArg {
    project: String,
    revision: u64,
    request: Value,
}

fn decode<T: serde::de::DeserializeOwned>(args: Value) -> Result<T, String> {
    serde_json::from_value(args).map_err(|error| error.to_string())
}

fn node_id(text: &str) -> Result<NodeId, String> {
    let id: NodeId = text.parse().map_err(|_| "invalid node ID")?;
    if text != id.to_string() {
        return Err("node ID must be a canonical decimal string".into());
    }
    Ok(id)
}

fn next_offset(offset: usize, count: usize, total: usize) -> Option<usize> {
    let end = offset.saturating_add(count);
    (end < total).then_some(end)
}

fn validate_workspace(graph: &Graph) -> Result<(), String> {
    if graph.nodes.len() > MAX_NODES {
        return Err("workspace exceeds node limit".into());
    }
    if graph.nodes.iter().any(|node| node.baked.is_some()) {
        return Err("baked nodes are not supported in the agent workspace".into());
    }
    graph_api::validate_safe(graph)
}

struct Workspace {
    project: String,
    graph: Graph,
    revision: u64,
    permissions: Permissions,
    evaluated: Option<Evaluation>,
}

impl Workspace {
    fn new(graph: Graph, permissions: Permissions) -> Result<Self, String> {
        validate_workspace(&graph)?;
        let epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "system clock before epoch")?
            .as_nanos();
        Ok(Self {
            project: format!("local-{}-{epoch}", std::process::id()),
            graph,
            revision: 0,
            permissions,
            evaluated: None,
        })
    }

    fn verify(&self, project: &str, revision: u64) -> Result<(), String> {
        if project != self.project {
            return Err("unknown workspace; obtain the current handle from agent_status".into());
        }
        if self.revision != revision {
            return Err("revision conflict; inspect the workspace again".into());
        }
        Ok(())
    }

    fn evaluation(&self) -> Result<&Evaluation, String> {
        self.evaluated
            .as_ref()
            .ok_or_else(|| "evaluate the current revision first".into())
    }

    // Port the read-only preview from #809 without adding a second transport.
    // Both projects are temporary; only native graph operations are performed.
    fn preview(&self, args: Value, budget: &Budget) -> Result<Value, String> {
        let bytes = serde_json::to_vec(&args).map_err(|error| error.to_string())?;
        let request = graph_api::parse_request(&bytes)?;
        if request.edits.len() > MAX_EDITS {
            return Err("too many preview edits".into());
        }
        let additions = request
            .edits
            .iter()
            .filter(|edit| matches!(edit, graph_api::Edit::Add { .. }))
            .count();
        if self.graph.nodes.len().saturating_add(additions) > MAX_NODES {
            return Err("preview may exceed workspace node limit".into());
        }
        let base = Project::new("Agent preview", self.graph.clone());
        let mut candidate = base.clone();
        let aliases = graph_api::apply(&mut candidate.graph, &request)?;
        validate_workspace(&candidate.graph)?;
        budget.check()?;
        let diff = nodes::project_diff::compare(&base, &candidate, false)?;
        budget.check()?;
        let evaluation = graph_api::evaluate(&candidate.graph, &|| budget.stopped())?;
        budget.check()?;
        if evaluation.cancelled {
            return Err("preview evaluation cancelled".into());
        }
        let report =
            nodes::diagnostics::diagnose_cancellable(&candidate.graph, &evaluation, || {
                budget.stopped()
            })
            .ok_or("preview diagnostics cancelled")?;
        budget.check()?;
        let success = report.summary.complete && report.summary.failed_count == 0;
        let outputs: Vec<_> = candidate
            .graph
            .nodes
            .iter()
            .filter(|node| node.kind == nodes::model::NodeKind::Output)
            .map(|node| {
                let count = evaluation
                    .outputs
                    .get(&node.id)
                    .and_then(|result| result.as_ref().ok())
                    .map(|tree| tree.item_count());
                json!({"id":node.id.to_string(),"disabled":node.off,"item_count":count})
            })
            .collect();
        let aliases: BTreeMap<_, _> = aliases
            .into_iter()
            .map(|(alias, id)| (alias, id.to_string()))
            .collect();
        Ok(json!({
            "applied":false,"snapshot_unchanged":true,"evaluation_succeeded":success,
            "manufacturability_verified":false,"diff":diff,"aliases":aliases,
            "output_nodes":outputs,"diagnostics":report
        }))
    }

    fn call(&mut self, name: &str, args: Value, budget: &Budget) -> Result<Value, String> {
        budget.check()?;
        match name {
            "agent_catalog" => {
                let page: CatalogPage = decode(args)?;
                let catalog = graph_api::catalog();
                let total = catalog.nodes.len();
                let nodes: Vec<_> = catalog
                    .nodes
                    .into_iter()
                    .skip(page.offset)
                    .take(PAGE)
                    .collect();
                Ok(json!({
                    "api_version": catalog.api_version, "total": total,
                    "next_offset": next_offset(page.offset, nodes.len(), total), "nodes": nodes
                }))
            }
            "agent_status" => {
                let _: EmptyArgs = decode(args)?;
                Ok(json!({
                    "project": self.project, "revision": self.revision,
                    "node_count": self.graph.nodes.len(),
                    "edit_allowed": self.permissions.edit, "export_allowed": self.permissions.export,
                    "evaluated": self.evaluated.is_some(), "persistent": false
                }))
            }
            "agent_graph" => {
                let arg: GraphPage = decode(args)?;
                self.verify(&arg.project, arg.revision)?;
                let total = self.graph.nodes.len();
                let nodes: Vec<_> = self
                    .graph
                    .nodes
                    .iter()
                    .skip(arg.offset)
                    .take(PAGE)
                    .map(node_json)
                    .collect();
                Ok(json!({
                    "revision": self.revision, "total": total,
                    "next_offset": next_offset(arg.offset, nodes.len(), total), "nodes": nodes
                }))
            }
            "agent_node" => {
                let arg: NodeArg = decode(args)?;
                self.verify(&arg.project, arg.revision)?;
                let node = self.graph.node(node_id(&arg.node)?).ok_or("unknown node")?;
                Ok(json!({"revision": self.revision, "node": node_json(node)}))
            }
            "nodes_preview" => self.preview(args, budget),
            "agent_edit" => {
                if !self.permissions.edit {
                    return Err("editing disabled by operator".into());
                }
                let arg: EditArg = decode(args)?;
                self.verify(&arg.project, arg.revision)?;
                let bytes = serde_json::to_vec(&arg.request).map_err(|error| error.to_string())?;
                let request = graph_api::parse_request(&bytes)?;
                if request.edits.is_empty() || request.edits.len() > MAX_EDITS {
                    return Err("transaction must contain 1 to 128 edits".into());
                }
                let additions = request
                    .edits
                    .iter()
                    .filter(|edit| matches!(edit, graph_api::Edit::Add { .. }))
                    .count();
                if self.graph.nodes.len().saturating_add(additions) > MAX_NODES {
                    return Err("transaction may exceed workspace node limit".into());
                }

                // The native API validates types, ranges, aliases, cycles and topology.
                // Keep a private candidate so a late cancellation cannot commit edits.
                let mut candidate = self.graph.clone();
                let aliases = graph_api::apply(&mut candidate, &request)?;
                validate_workspace(&candidate)?;
                let revision = self.revision.checked_add(1).ok_or("revision exhausted")?;
                let aliases: BTreeMap<_, _> = aliases
                    .into_iter()
                    .map(|(alias, id)| (alias, id.to_string()))
                    .collect();
                let result = json!({"revision": revision, "aliases": aliases, "committed": true});
                budget.commit()?;
                self.graph = candidate;
                self.revision = revision;
                self.evaluated = None;
                Ok(result)
            }
            "agent_evaluate" => {
                let arg: Revision = decode(args)?;
                self.verify(&arg.project, arg.revision)?;
                let evaluation = graph_api::evaluate(&self.graph, &|| budget.stopped())?;
                budget.check()?;
                if evaluation.cancelled {
                    return Err("evaluation cancelled".into());
                }
                let mut weight = 0usize;
                for tree in evaluation
                    .outputs
                    .values()
                    .filter_map(|result| result.as_ref().ok())
                {
                    budget.check()?;
                    weight = weight.saturating_add(tree.weight());
                    if weight > MAX_RETAINED_WEIGHT {
                        return Err("evaluated data exceeds retention budget".into());
                    }
                }
                let report =
                    nodes::diagnostics::diagnose_cancellable(&self.graph, &evaluation, || {
                        budget.stopped()
                    })
                    .ok_or("diagnostics cancelled")?;
                let result = json!({
                    "revision": self.revision, "summary": report.summary,
                    "manufacturability_verified": false
                });
                budget.commit()?;
                self.evaluated = Some(evaluation);
                Ok(result)
            }
            "agent_errors" => {
                let arg: GraphPage = decode(args)?;
                self.verify(&arg.project, arg.revision)?;
                let evaluated = self.evaluation()?;
                let errors: Vec<_> = evaluated
                    .outputs
                    .iter()
                    .filter_map(|(id, result)| result.as_ref().err().map(|error| (id, error)))
                    .collect();
                let total = errors.len();
                let items: Vec<_> = errors.into_iter().skip(arg.offset).take(PAGE)
                    .map(|(id, error)| json!({
                        "node": id.to_string(), "message": error.chars().take(512).collect::<String>(),
                        "truncated": error.chars().nth(512).is_some()
                    })).collect();
                Ok(json!({
                    "revision": self.revision, "total": total,
                    "next_offset": next_offset(arg.offset, items.len(), total), "errors": items
                }))
            }
            "agent_geometry" => {
                let arg: NodeArg = decode(args)?;
                self.verify(&arg.project, arg.revision)?;
                let id = node_id(&arg.node)?;
                let tree = self
                    .evaluation()?
                    .outputs
                    .get(&id)
                    .ok_or("no evaluated output for node")?
                    .as_ref()
                    .map_err(|_| "node evaluation failed; see agent_errors")?;
                let mut kinds = BTreeMap::<String, usize>::new();
                let mut mesh_vertices = 0usize;
                let mut mesh_triangles = 0usize;
                let mut bounds: Option<[[f64; 3]; 2]> = None;
                let mut omitted_geometry = 0usize;
                for item in tree.branches.values().flatten() {
                    budget.check()?;
                    *kinds.entry(format!("{:?}", item.kind())).or_default() += 1;
                    let points: &[[f64; 3]] = match item {
                        CadValue::Mesh(mesh) => {
                            mesh_vertices = mesh_vertices.saturating_add(mesh.vertices.len());
                            mesh_triangles = mesh_triangles.saturating_add(mesh.triangles.len());
                            &mesh.vertices
                        }
                        CadValue::Point(point) => std::slice::from_ref(point),
                        CadValue::Curve(curve) => &curve.points,
                        CadValue::Number(_) => &[],
                        _ => {
                            omitted_geometry += 1;
                            &[]
                        }
                    };
                    for chunk in points.chunks(1024) {
                        budget.check()?;
                        for &point in chunk {
                            if !point.iter().all(|coordinate| coordinate.is_finite()) {
                                return Err("non-finite geometry coordinate".into());
                            }
                            let limits = bounds.get_or_insert([point, point]);
                            for (axis, coordinate) in point.into_iter().enumerate() {
                                limits[0][axis] = limits[0][axis].min(coordinate);
                                limits[1][axis] = limits[1][axis].max(coordinate);
                            }
                        }
                    }
                }
                Ok(json!({
                    "revision": self.revision, "node": arg.node,
                    "branch_count": tree.branches.len(), "item_count": tree.item_count(),
                    "types": kinds, "mesh_vertices": mesh_vertices,
                    "mesh_triangles": mesh_triangles, "sampled_bounds": bounds,
                    "geometry_items_omitted_from_bounds": omitted_geometry,
                    "manufacturability_verified": false
                }))
            }
            "agent_export_3mf" => {
                if !self.permissions.export {
                    return Err("export disabled by operator".into());
                }
                let arg: NodeArg = decode(args)?;
                self.verify(&arg.project, arg.revision)?;
                let id = node_id(&arg.node)?;
                let evaluation = self.evaluation()?;
                if evaluation.outputs.values().any(Result::is_err) {
                    return Err("export requires an evaluation with no node errors".into());
                }
                let tree = evaluation
                    .outputs
                    .get(&id)
                    .ok_or("unknown output")?
                    .as_ref()
                    .map_err(|_| "node evaluation failed")?;
                let mut bodies: Vec<Mesh> = Vec::new();
                let mut size = 0usize;
                for item in tree.branches.values().flatten() {
                    budget.check()?;
                    let CadValue::Mesh(mesh) = item else {
                        return Err("only explicit mesh values can be exported".into());
                    };
                    size = size
                        .saturating_add(mesh.vertices.len())
                        .saturating_add(mesh.triangles.len())
                        .saturating_add(1);
                    if size > MAX_EXPORT_ITEMS {
                        return Err("inline export exceeds mesh budget".into());
                    }
                    bodies.push(mesh.as_ref().clone());
                }
                if bodies.is_empty() {
                    return Err("no meshes to export".into());
                }
                let bytes = stl_export::encode_3mf(&bodies)?;
                budget.check()?;
                if bytes.len() > MAX_EXPORT_BYTES {
                    return Err("inline export exceeds byte budget".into());
                }
                let mut hex = String::with_capacity(bytes.len() * 2);
                const DIGITS: &[u8; 16] = b"0123456789abcdef";
                for byte in &bytes {
                    hex.push(char::from(DIGITS[usize::from(byte >> 4)]));
                    hex.push(char::from(DIGITS[usize::from(byte & 15)]));
                }
                Ok(json!({
                    "revision": self.revision, "format": "3mf", "encoding": "hex",
                    "byte_count": bytes.len(), "data": hex, "file_written": false
                }))
            }
            _ => Err("unknown or unavailable tool".into()),
        }
    }
}

fn node_json(node: &nodes::model::Node) -> Value {
    let inputs: BTreeMap<_, _> = node
        .inputs
        .iter()
        .map(|(key, source)| (key, source.to_string()))
        .collect();
    json!({
        "id": node.id.to_string(), "kind": node.kind, "params": node.params,
        "inputs": inputs, "disabled": node.off, "position": node.position
    })
}

fn object(properties: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": properties,
        "required": required, "additionalProperties": false})
}

fn edit_schema() -> Value {
    let alias = json!({"type": "string", "minLength": 1, "maxLength": 64});
    let position = json!({"type": "array", "items": {"type": "number"},
        "minItems": 2, "maxItems": 2});
    let kind = json!({"type": "string"});
    let variants = [
        object(
            json!({"op":{"const":"add"}, "alias":alias, "kind":kind,
            "position":position}),
            &["op", "alias", "kind", "position"],
        ),
        object(
            json!({"op":{"const":"connect"}, "from":alias, "to":alias,
            "input":alias}),
            &["op", "from", "to", "input"],
        ),
        object(
            json!({"op":{"const":"set"}, "node":alias, "input":alias,
            "value":{"type":"number"}}),
            &["op", "node", "input", "value"],
        ),
        object(
            json!({"op":{"const":"disconnect"}, "to":alias, "input":alias}),
            &["op", "to", "input"],
        ),
        object(
            json!({"op":{"const":"reset"}, "node":alias, "input":alias}),
            &["op", "node", "input"],
        ),
        object(
            json!({"op":{"const":"move"}, "node":alias, "position":position}),
            &["op", "node", "position"],
        ),
        object(
            json!({"op":{"const":"remove"}, "node":alias}),
            &["op", "node"],
        ),
    ];
    object(
        json!({
            "project": {"type":"string", "minLength":1,"maxLength":128}, "revision": {"type":"integer", "minimum":0},
            "request": object(json!({"api_version":{"const":graph_api::API_VERSION},
                "edits":{"type":"array", "minItems":1, "maxItems":MAX_EDITS,
                    "items":{"oneOf":variants}}}), &["api_version", "edits"])
        }),
        &["project", "revision", "request"],
    )
}

fn tool(name: &str, description: &str, schema: Value, read_only: bool) -> Value {
    json!({"name": name, "description": description, "inputSchema": schema,
        "outputSchema": output_schema(name),
        "annotations": {"readOnlyHint": read_only, "openWorldHint": false}})
}

fn output_schema(name: &str) -> Value {
    let integer = json!({"type":"integer","minimum":0});
    let string = json!({"type":"string"});
    let boolean = json!({"type":"boolean"});
    let pagination = json!({"type":["integer","null"],"minimum":0});
    match name {
        "agent_catalog" => object(
            json!({
                "api_version":integer,"total":integer,"next_offset":pagination,
                "nodes":{"type":"array","items":{"type":"object"}}
            }),
            &["api_version", "total", "next_offset", "nodes"],
        ),
        "agent_status" => object(
            json!({
                "project":string,"revision":integer,"node_count":integer,
                "edit_allowed":boolean,"export_allowed":boolean,"evaluated":boolean,
                "persistent":{"const":false}
            }),
            &[
                "project",
                "revision",
                "node_count",
                "edit_allowed",
                "export_allowed",
                "evaluated",
                "persistent",
            ],
        ),
        "agent_graph" => object(
            json!({
                "revision":integer,"total":integer,"next_offset":pagination,
                "nodes":{"type":"array","items":{"type":"object"}}
            }),
            &["revision", "total", "next_offset", "nodes"],
        ),
        "agent_node" => object(
            json!({
                "revision":integer,"node":{"type":"object"}
            }),
            &["revision", "node"],
        ),
        "nodes_preview" => object(
            json!({
                "applied":{"const":false},"snapshot_unchanged":{"const":true},
                "evaluation_succeeded":boolean,"manufacturability_verified":{"const":false},
                "diff":{"type":"object"},"aliases":{"type":"object","additionalProperties":{"type":"string"}},
                "output_nodes":{"type":"array","items":{"type":"object"}},
                "diagnostics":{"type":"object"}
            }),
            &[
                "applied",
                "snapshot_unchanged",
                "evaluation_succeeded",
                "manufacturability_verified",
                "diff",
                "aliases",
                "output_nodes",
                "diagnostics",
            ],
        ),
        "agent_edit" => object(
            json!({
                "revision":integer,"aliases":{"type":"object","additionalProperties":{"type":"string"}},
                "committed":{"const":true}
            }),
            &["revision", "aliases", "committed"],
        ),
        "agent_evaluate" => object(
            json!({
                "revision":integer,"summary":{"type":"object"},
                "manufacturability_verified":{"const":false}
            }),
            &["revision", "summary", "manufacturability_verified"],
        ),
        "agent_errors" => object(
            json!({
                "revision":integer,"total":integer,"next_offset":pagination,
                "errors":{"type":"array","items":{"type":"object"}}
            }),
            &["revision", "total", "next_offset", "errors"],
        ),
        "agent_geometry" => object(
            json!({
                "revision":integer,"node":string,"branch_count":integer,"item_count":integer,
                "types":{"type":"object","additionalProperties":integer},
                "mesh_vertices":integer,"mesh_triangles":integer,
                "sampled_bounds":{"type":["array","null"],"items":{"type":"array",
                    "items":{"type":"number"},"minItems":3,"maxItems":3},"minItems":2,"maxItems":2},
                "geometry_items_omitted_from_bounds":integer,"manufacturability_verified":{"const":false}
            }),
            &[
                "revision",
                "node",
                "branch_count",
                "item_count",
                "types",
                "mesh_vertices",
                "mesh_triangles",
                "sampled_bounds",
                "geometry_items_omitted_from_bounds",
                "manufacturability_verified",
            ],
        ),
        "agent_export_3mf" => object(
            json!({
                "revision":integer,"format":{"const":"3mf"},"encoding":{"const":"hex"},
                "byte_count":integer,"data":string,"file_written":{"const":false}
            }),
            &[
                "revision",
                "format",
                "encoding",
                "byte_count",
                "data",
                "file_written",
            ],
        ),
        _ => json!({"type":"object"}),
    }
}

fn tools(permissions: Permissions) -> Vec<Value> {
    let project = json!({"type":"string","minLength":1,"maxLength":128});
    let revision = json!({"type": "integer", "minimum": 0});
    let offset = json!({"type": "integer", "minimum": 0});
    let node = json!({"type": "string", "pattern": "^(0|[1-9][0-9]{0,19})$"});
    let revision_schema = object(
        json!({"project":project,"revision":revision}),
        &["project", "revision"],
    );
    let page_schema = object(
        json!({"project":project,"revision":revision,"offset":offset}),
        &["project", "revision"],
    );
    let node_schema = object(
        json!({"project":project,"revision":revision,"node":node}),
        &["project", "revision", "node"],
    );
    let mut result = vec![
        tool(
            "agent_catalog",
            "Page of permitted native node types and inputs.",
            object(json!({"offset":offset}), &[]),
            true,
        ),
        tool(
            "agent_status",
            "Get the explicit local workspace handle and its revision.",
            object(json!({}), &[]),
            true,
        ),
        tool(
            "agent_graph",
            "Page of nodes, parameters and connections at a revision.",
            page_schema.clone(),
            true,
        ),
        tool(
            "agent_node",
            "Read a native node and its parameters.",
            node_schema.clone(),
            true,
        ),
        tool(
            "agent_evaluate",
            "Evaluate the named workspace revision; no file is written.",
            revision_schema,
            true,
        ),
        tool(
            "agent_errors",
            "Page of errors from the current evaluated revision.",
            page_schema,
            true,
        ),
        tool(
            "agent_geometry",
            "Get output types, mesh counts and sampled point/curve/mesh bounds; not geometry certification.",
            node_schema.clone(),
            true,
        ),
    ];
    result.push(tool(
        "nodes_preview",
        "Evaluate temporary native edits and return a diff; never commit or save.",
        edit_schema()["properties"]["request"].clone(),
        true,
    ));
    if permissions.edit {
        result.push(tool("agent_edit",
            "Commit one atomic native edit batch to the in-memory graph; requires current revision.",
            edit_schema(), false));
    }
    if permissions.export {
        result.push(tool(
            "agent_export_3mf",
            "Return bounded 3MF bytes as hex; never writes a file.",
            node_schema,
            true,
        ));
    }
    result
}

fn available(name: &str, permissions: Permissions) -> bool {
    match name {
        "agent_catalog" | "agent_status" | "agent_graph" | "agent_node" | "agent_evaluate"
        | "agent_errors" | "agent_geometry" | "nodes_preview" => true,
        | "agent_errors" | "agent_geometry" => true,
        "agent_edit" => permissions.edit,
        "agent_export_3mf" => permissions.export,
        _ => false,
    }
}

fn rpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn rpc_result(id: Value, mut result: Value) -> Value {
    result["resultType"] = json!("complete");
    result["_meta"] = json!({"io.modelcontextprotocol/serverInfo":{
        "name":"nodes-agent","version":env!("CARGO_PKG_VERSION")
    }});
    json!({"jsonrpc":"2.0","id":id,"result":result})
}

fn valid_id(id: &Value) -> bool {
    id.is_i64() || id.is_u64() || id.as_str().is_some_and(|text| text.len() <= 128)
}

fn dispatch(workspace: &mut Workspace, message: &Value, budget: &Budget) -> Value {
    let id = message.get("id").cloned().unwrap_or(Value::Null);
    if message["jsonrpc"] != "2.0" || !valid_id(&id) || !message["method"].is_string() {
        return rpc_error(Value::Null, -32600, "Invalid Request");
    }
    let method = message["method"].as_str().unwrap_or_default();
    let params = &message["params"];
    if !params.is_object() {
        return rpc_error(id, -32602, "params object required");
    }
    let meta = &params["_meta"];
    let Some(version) = meta["io.modelcontextprotocol/protocolVersion"].as_str() else {
        return rpc_error(id, -32602, "MCP 2026-07-28 per-request metadata required");
    };
    if version != VERSION {
        return json!({"jsonrpc":"2.0","id":id,"error":{
            "code":-32022,"message":"Unsupported protocol version",
            "data":{"supported":SUPPORTED,"requested":version}
            "data":{"supported":[VERSION],"requested":version}
        }});
    }
    if !meta["io.modelcontextprotocol/clientCapabilities"].is_object() {
        return rpc_error(id, -32602, "clientCapabilities object required");
    }
    match method {
        "server/discover" => rpc_result(
            id,
            json!({
                "supportedVersions":SUPPORTED,"capabilities":{"tools":{}},
                "supportedVersions":[VERSION],"capabilities":{"tools":{}},
                "instructions":"Call agent_status for an explicit workspace handle. Edits are process-local and never save the source."
            }),
        ),
        "ping" => rpc_result(id, json!({})),
        "tools/list" => {
            if params.get("cursor").is_some() {
                return rpc_error(id, -32602, "no pagination cursor was issued");
            }
            rpc_result(id, json!({"tools":tools(workspace.permissions)}))
        }
        "tools/call" => {
            let Some(name) = params["name"].as_str() else {
                return rpc_error(id, -32602, "tool name required");
            };
            if !available(name, workspace.permissions) {
                eprintln!(
                    "{}",
                    json!({"event":"agent_tool_denied","revision":workspace.revision})
                );
                return rpc_error(id, -32602, "unknown or unavailable tool");
            }
            let before = workspace.revision;
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            if !args.is_object() {
                return rpc_error(id, -32602, "tool arguments must be an object");
            }
            let outcome = workspace.call(name, args, budget).and_then(|value| {
                if budget.cancelled.load(Ordering::Acquire) != COMPLETED {
                    budget.check()?;
                }
                Ok(value)
            });
            // Do not log project paths, node values, request IDs or arguments.
            eprintln!(
                "{}",
                json!({"event":"agent_tool","tool":name,
                "revision_before":before,"revision_after":workspace.revision,
                "ok":outcome.is_ok(),"elapsed_ms":budget.start.elapsed().as_millis()})
            );
            let (value, failed) = match outcome {
                Ok(value) => (value, false),
                Err(error) => (
                    json!({"error":error.chars().take(1024).collect::<String>()}),
                    true,
                ),
            };
            let text = value.to_string();
            if text.len() > MAX_RESPONSE / 3 {
                return rpc_result(
                    id,
                    json!({"isError":true,"content":[
                        {"type":"text","text":"tool response exceeds size limit"}
                    ]}),
                );
            }
            // Error payloads do not claim to match the successful output schema.
            let result = if failed {
                json!({"isError":true,"content":[{"type":"text","text":text}]})
            } else {
                json!({"isError":false,"structuredContent":value,
                    "content":[{"type":"text","text":text}]})
            };
            rpc_result(id, result)
        }
        _ => rpc_error(id, -32601, "Method not found"),
    }
}

// Legacy initialization is connection-local. Modern requests need no handshake
// and always validate their own metadata. A client-launched subprocess is one
// trust boundary; a client cannot switch eras after selecting one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Session {
    Fresh,
    Modern,
    AwaitingInitialized,
    LegacyReady,
}

fn initialize(message: &Value) -> (Value, bool) {
    let id = message["id"].clone();
    let params = &message["params"];
    let Some(requested) = params["protocolVersion"].as_str() else {
        return (rpc_error(id, -32602, "protocolVersion required"), false);
    };
    if !params["capabilities"].is_object()
        || !params["clientInfo"]["name"].is_string()
        || !params["clientInfo"]["version"].is_string()
    {
        return (
            rpc_error(id, -32602, "clientInfo and capabilities required"),
            false,
        );
    }
    let selected = if requested == LEGACY_STRUCTURED_VERSION {
        LEGACY_STRUCTURED_VERSION
    } else {
        LEGACY_VERSION
    };
    (
        json!({
            "jsonrpc":"2.0","id":id,"result":{
                "protocolVersion":selected,"capabilities":{"tools":{}},
                "serverInfo":{"name":"nodes-agent","version":env!("CARGO_PKG_VERSION")},
                "instructions":"Call agent_status for the process-local workspace handle."
            }
        }),
        true,
    )
}

fn legacy_dispatch(workspace: &mut Workspace, mut message: Value, budget: &Budget) -> Value {
    if message["method"] == "server/discover" {
        return rpc_error(
            message["id"].clone(),
            -32601,
            "Method not found in legacy MCP",
        );
    }
    // The same tool registry, authorization and implementation are used in both
    // eras. Synthesize metadata internally, never trust it as authorization.
    if message.get("params").is_none() {
        message["params"] = json!({});
    }
    message["params"]["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion":VERSION,
        "io.modelcontextprotocol/clientCapabilities":{}
    });
    let mut response = dispatch(workspace, &message, budget);
    if let Some(result) = response.get_mut("result").and_then(Value::as_object_mut) {
        result.remove("resultType");
        result.remove("_meta");
    }
    response
}

struct Active {
    id: Value,
    cancelled: Arc<AtomicU8>,
}

fn cancel_active(active: &Active) {
    let _ =
        active
            .cancelled
            .compare_exchange(RUNNING, CANCELLED, Ordering::AcqRel, Ordering::Acquire);
}

struct Job {
    message: Value,
    budget: Budget,
    legacy: bool,
}

fn write_response(response: &Value) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(response).map_err(io::Error::other)?;
    // Include the newline in the bound and keep the connection usable even if
    // JSON escaping expands a result beyond the size estimate.
    if bytes.len() >= MAX_RESPONSE {
        let id = response.get("id").cloned().unwrap_or(Value::Null);
        let id = if valid_id(&id) { id } else { Value::Null };
        bytes = serde_json::to_vec(&rpc_error(id, 1003, "response exceeds size limit"))
            .map_err(io::Error::other)?;
struct Job {
    message: Value,
    budget: Budget,
}

fn write_response(response: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(response).map_err(io::Error::other)?;
    if bytes.len() > MAX_RESPONSE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "response too large",
        ));
    }
    let mut out = io::stdout().lock();
    out.write_all(&bytes)?;
    out.write_all(b"\n")?;
    out.flush()
}

fn read_requests(active: &Mutex<Option<Active>>, sender: mpsc::SyncSender<Job>) -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut session = Session::Fresh;
    loop {
        let mut line = Vec::new();
        let count = (&mut input)
            .take((MAX_LINE + 1) as u64)
            .read_until(b'\n', &mut line)?;
        if count == 0 {
            return Ok(());
        }
        if count > MAX_LINE || !line.ends_with(b"\n") {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "oversized or unterminated request",
        if count > MAX_LINE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "request too large",
            ));
        }
        let message: Value = match serde_json::from_slice(&line) {
            Ok(message) => message,
            Err(_) => {
                write_response(&rpc_error(Value::Null, -32700, "Parse error"))?;
                continue;
            }
        };
        if message["jsonrpc"] != "2.0" || !message["method"].is_string() {
            write_response(&rpc_error(Value::Null, -32600, "Invalid Request"))?;
            continue;
        }
        let mut slot = active
            .lock()
            .map_err(|_| io::Error::other("active request poisoned"))?;
        let Some(id) = message.get("id").cloned() else {
            if message["method"] == "notifications/cancelled"
                && let Some(current) = slot.as_ref()
                && message["params"]["requestId"] == current.id
            {
                cancel_active(current);
            } else if message["method"] == "notifications/initialized"
                && session == Session::AwaitingInitialized
                && message.get("params").is_none_or(Value::is_object)
            {
                session = Session::LegacyReady;
                // A transaction that already crossed its commit point is complete.
                let _ = current.cancelled.compare_exchange(
                    RUNNING,
                    CANCELLED,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                );
            }
            // Notifications never receive a response.
            continue;
        };
        if !valid_id(&id) {
            write_response(&rpc_error(Value::Null, -32600, "Invalid ID"))?;
            continue;
        }
        if let Some(current) = slot.as_ref() {
            let reply = if current.id == id {
                rpc_error(Value::Null, -32600, "Duplicate in-flight ID")
            } else {
                // Application-defined code outside the reserved JSON-RPC range.
                rpc_error(id, 1001, "Workspace busy; retry after the active request")
            };
            write_response(&reply)?;
            continue;
        }
        if message
            .get("params")
            .is_some_and(|params| !params.is_object())
        {
            write_response(&rpc_error(id, -32602, "params must be an object"))?;
            continue;
        }
        let method = message["method"].as_str().unwrap_or_default();
        let meta = &message["params"]["_meta"];
        let modern = meta
            .get("io.modelcontextprotocol/protocolVersion")
            .is_some();
        if method == "initialize" {
            if session != Session::Fresh || modern {
                write_response(&rpc_error(id, -32600, "Invalid initialization state"))?;
            } else {
                let (response, accepted) = initialize(&message);
                write_response(&response)?;
                if accepted {
                    session = Session::AwaitingInitialized;
                }
            }
            continue;
        }
        let legacy = matches!(session, Session::AwaitingInitialized | Session::LegacyReady);
        if legacy && modern {
            write_response(&rpc_error(id, -32600, "Cannot mix MCP protocol eras"))?;
            continue;
        }
        if session == Session::AwaitingInitialized && method != "ping" {
            write_response(&rpc_error(id, 1002, "Wait for notifications/initialized"))?;
            continue;
        }
        if session == Session::Fresh && !modern && method == "ping" {
            write_response(&json!({"jsonrpc":"2.0","id":id,"result":{}}))?;
            continue;
        }
        if session == Session::Fresh
            && meta["io.modelcontextprotocol/protocolVersion"] == VERSION
            && meta["io.modelcontextprotocol/clientCapabilities"].is_object()
        {
            session = Session::Modern;
        }
        let budget = Budget::new();
        *slot = Some(Active {
            id,
            cancelled: Arc::clone(&budget.cancelled),
        });
        sender
            .send(Job {
                message,
                budget,
                legacy,
            })
            .send(Job { message, budget })
            .map_err(|_| io::Error::other("workspace stopped"))?;
    }
}

fn serve(mut workspace: Workspace) -> io::Result<()> {
    let active = Arc::new(Mutex::new(None));
    let reader_active = Arc::clone(&active);
    let (sender, receiver) = mpsc::sync_channel::<Job>(1);
    let reader = std::thread::spawn(move || {
        let result = read_requests(&reader_active, sender);
        // EOF and malformed framing close the process-local workspace. Stop
        // active cooperative work rather than committing after disconnect.
        if let Ok(slot) = reader_active.lock()
            && let Some(active) = slot.as_ref()
        {
            cancel_active(active);
        }
        result
    });
    for job in receiver {
        let response = if job.legacy {
            legacy_dispatch(&mut workspace, job.message, &job.budget)
        } else {
            dispatch(&mut workspace, &job.message, &job.budget)
        };
    let reader = std::thread::spawn(move || read_requests(&reader_active, sender));
    for job in receiver {
        let response = dispatch(&mut workspace, &job.message, &job.budget);
        // Finish the reply and release the active slot under the same lock so
        // sequential clients do not observe a false busy result.
        let mut slot = active
            .lock()
            .map_err(|_| io::Error::other("active request poisoned"))?;
        if job.budget.cancelled.load(Ordering::Acquire) != CANCELLED {
            write_response(&response)?;
        }
        *slot = None;
    }
    reader
        .join()
        .map_err(|_| io::Error::other("reader panicked"))?
}

fn launch() -> Result<Workspace, String> {
    let mut permissions = Permissions::default();
    let mut source = None;
    for arg in std::env::args_os().skip(1) {
        if arg == "--allow-edit" {
            permissions.edit = true;
        } else if arg == "--allow-export" {
            permissions.export = true;
        } else if source.is_none() {
            source = Some(arg);
        } else {
            return Err("only one startup project is allowed".into());
        }
    }
    let source = source
        .ok_or("usage: nodes-agent [--allow-edit] [--allow-export] --empty | PROJECT.morph")?;
    let project = if source == "--empty" {
        Project::new("Agent workspace", Graph::default())
    } else {
        graph_api::load_safe(Path::new(&source))?
    };
    Workspace::new(project.graph, permissions)
}

fn main() -> ExitCode {
    match launch().and_then(|workspace| serve(workspace).map_err(|error| error.to_string())) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("nodes-agent: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace(edit: bool, export: bool) -> Workspace {
        let mut ws = Workspace::new(Graph::default(), Permissions { edit, export }).unwrap();
        ws.project = "local".into();
        ws
    }

    fn call(ws: &mut Workspace, name: &str, args: Value) -> Result<Value, String> {
        ws.call(name, args, &Budget::new())
    }

    fn edit(revision: u64, edits: Value) -> Value {
        json!({"project":"local","revision":revision,
            "request":{"api_version":1,"edits":edits}})
    }

    fn box_edit() -> Value {
        json!([{"op":"add","alias":"box","kind":"box","position":[0,0]}])
    }

    fn rpc(method: &str, params: Value) -> Value {
        let mut params = params;
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion":VERSION,
            "io.modelcontextprotocol/clientCapabilities":{}
        });
        json!({"jsonrpc":"2.0","id":1,"method":method,"params":params})
    }

    #[test]
    fn default_permissions_and_strict_arguments() {
        let mut ws = workspace(false, false);
        assert!(call(&mut ws, "agent_edit", edit(0, box_edit())).is_err());
        assert!(call(&mut ws, "agent_export_3mf", json!({})).is_err());
        assert!(
            call(
                &mut ws,
                "agent_status",
                json!({"project":"local","path":"secret"})
            )
            .is_err()
        );
        assert!(call(&mut ws, "agent_status", json!({"project":"unknown"})).is_err());
        assert_eq!(ws.revision, 0);
    }

    #[test]
    fn atomic_commit_stale_revision_and_rollback() {
        let mut ws = workspace(true, false);
        let bad = json!([
            {"op":"add","alias":"box","kind":"box","position":[0,0]},
            {"op":"set","node":"missing","input":"x","value":5}
        ]);
        assert!(call(&mut ws, "agent_edit", edit(0, bad)).is_err());
        assert!(ws.graph.nodes.is_empty());
        assert_eq!(ws.revision, 0);
        let commit = call(&mut ws, "agent_edit", edit(0, box_edit())).unwrap();
        assert_eq!(commit["revision"], 1);
        assert!(commit["aliases"]["box"].is_string());
        let before = ws.graph.clone();
        assert!(call(&mut ws, "agent_edit", edit(0, box_edit())).is_err());
        assert_eq!(ws.graph, before);
        assert_eq!(ws.revision, 1);
    }

    #[test]
    fn forbidden_node_and_cancelled_mutation() {
        let mut ws = workspace(true, false);
        let budget = Budget::new();
        let script = json!([{"op":"add","alias":"script","kind":"script","position":[0,0]}]);
        assert!(call(&mut ws, "agent_edit", edit(0, script)).is_err());
        budget.cancelled.store(CANCELLED, Ordering::Release);
        assert!(ws.call("agent_edit", edit(0, box_edit()), &budget).is_err());
        assert_eq!(ws.revision, 0);
        assert!(ws.graph.nodes.is_empty());
    }

    #[test]
    fn deadline_and_commit_cancellation_order() {
        let mut ws = workspace(true, false);
        let expired = Budget {
            start: Instant::now() - TIMEOUT,
            cancelled: Arc::new(AtomicU8::new(RUNNING)),
        };
        assert!(
            ws.call("agent_edit", edit(0, box_edit()), &expired)
                .is_err()
        );
        assert_eq!(ws.revision, 0);
        let budget = Budget::new();
        assert!(budget.commit().is_ok());
        assert!(
            budget
                .cancelled
                .compare_exchange(RUNNING, CANCELLED, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        );
        assert_eq!(budget.cancelled.load(Ordering::Acquire), COMPLETED);
    }

    #[test]
    fn modern_metadata_and_tool_discovery() {
        let mut ws = workspace(false, false);
        let budget = Budget::new();
        let missing = json!({"jsonrpc":"2.0","id":1,"method":"tools/list"});
        assert_eq!(
            dispatch(&mut ws, &missing, &budget)["error"]["code"],
            -32602
        );
        let mut unsupported = rpc("server/discover", json!({}));
        unsupported["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"] =
            json!("2025-11-25");
        assert_eq!(
            dispatch(&mut ws, &unsupported, &budget)["error"]["code"],
            -32022
        );
        let response = dispatch(&mut ws, &rpc("server/discover", json!({})), &budget);
        assert_eq!(response["result"]["resultType"], "complete");
        assert_eq!(response["result"]["supportedVersions"][0], VERSION);
        let response = dispatch(&mut ws, &rpc("tools/list", json!({})), &budget);
        assert_eq!(response["result"]["tools"].as_array().unwrap().len(), 8);
        assert_eq!(response["result"]["tools"].as_array().unwrap().len(), 7);
        let forbidden = rpc(
            "tools/call",
            json!({"name":"agent_edit","arguments":edit(0,box_edit())}),
        );
        assert_eq!(
            dispatch(&mut ws, &forbidden, &budget)["error"]["code"],
            -32602
        );
    }

    #[test]
    fn preview_uses_existing_graph_api_without_mutation() {
        let mut ws = workspace(false, false);
        let preview = call(
            &mut ws,
            "nodes_preview",
            json!({"api_version":1,"edits":box_edit()}),
        )
        .unwrap();
        assert_eq!(preview["applied"], false);
        assert_eq!(preview["snapshot_unchanged"], true);
        assert_eq!(ws.revision, 0);
        assert!(ws.graph.nodes.is_empty());
        assert!(ws.evaluated.is_none());
    }

    #[test]
    fn cancellation_does_not_cross_the_commit_point() {
        let budget = Budget::new();
        let active = Active {
            id: json!(1),
            cancelled: Arc::clone(&budget.cancelled),
        };
        cancel_active(&active);
        assert!(budget.check().is_err());
        assert!(budget.commit().is_err());
        let committed = Budget::new();
        committed.commit().unwrap();
        cancel_active(&Active {
            id: json!(2),
            cancelled: Arc::clone(&committed.cancelled),
        });
        assert_eq!(committed.cancelled.load(Ordering::Acquire), COMPLETED);
    }

    #[test]
    fn evaluation_export_and_revision_invalidation() {
        let mut ws = workspace(true, true);
        let result = call(&mut ws, "agent_edit", edit(0, box_edit())).unwrap();
        let id = result["aliases"]["box"].as_str().unwrap();
        let node = json!({"project":"local","revision":1,"node":id});
        assert!(call(&mut ws, "agent_geometry", node.clone()).is_err());
        call(
            &mut ws,
            "agent_evaluate",
            json!({"project":"local","revision":1}),
        )
        .unwrap();
        let geometry = call(&mut ws, "agent_geometry", node.clone()).unwrap();
        assert_eq!(geometry["mesh_triangles"], 12);
        assert!(geometry["sampled_bounds"].is_array());
        let export = call(&mut ws, "agent_export_3mf", node.clone()).unwrap();
        assert_eq!(export["file_written"], false);
        assert!(export["data"].as_str().unwrap().starts_with("504b0304"));
        call(
            &mut ws,
            "agent_edit",
            edit(
                1,
                json!([
                    {"op":"move","node":id,"position":[10,20]}
                ]),
            ),
        )
        .unwrap();
        assert!(ws.evaluated.is_none());
        assert!(call(&mut ws, "agent_geometry", node).is_err());
    }

    #[test]
    fn schema_rejects_unknown_fields_and_paging_overflow() {
        let mut ws = workspace(true, false);
        let response = call(&mut ws, "agent_catalog", json!({"offset":usize::MAX})).unwrap();
        assert_eq!(response["next_offset"], Value::Null);
        let malformed = edit(
            0,
            json!([
                {"op":"add","alias":"box","kind":"box","position":[0,0],"path":"secret"}
            ]),
        );
        assert!(call(&mut ws, "agent_edit", malformed).is_err());
        assert_eq!(ws.revision, 0);
        assert!(node_id("01").is_err());
        assert!(node_id("18446744073709551616").is_err());
    }
}
