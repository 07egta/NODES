//! CLI adapters for the existing experimental typed endpoint API.
use super::{
    CliError, MAX_ERROR_CHARS, PREVIEW_ITEMS, load_project, problem, protect_input, tree_summary,
};
use nodes::graph_api;
use nodes::model::{NodeId, Tree};
use nodes::multi_port::demand::PortDemandEvaluator;
use nodes::multi_port::{
    PORT_SCHEMA_VERSION, PortEvaluator, PortProject, PortRef, declared_outputs,
};
use nodes::persistence;
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::Path;
use std::time::{Duration, Instant};

fn endpoint(source: PortRef) -> Json {
    json!({"node": source.node.to_string(), "port": source.port})
}

fn load(path: &Path) -> Result<PortProject, CliError> {
    PortProject::load_tagged(path).map_err(|message| problem("invalid_project", message))
}

pub(super) fn migrate(source: &Path, destination: &Path) -> Result<Json, CliError> {
    protect_input(
        source,
        destination,
        "Port migration requires a separate output.",
    )?;
    let project = PortProject::from_legacy(load_project(source)?)
        .map_err(|message| problem("invalid_project", message))?;
    project
        .validate_safe(&[])
        .map_err(|message| problem("invalid_graph", message))?;
    let bytes = project
        .encode()
        .map_err(|message| problem("invalid_project", message))?;
    persistence::save_bytes_atomic(destination, &bytes)
        .map_err(|message| problem("save_failed", message))?;
    Ok(json!({
        "destination": destination.to_string_lossy(),
        "port_schema_version": PORT_SCHEMA_VERSION,
        "wire_count": project.wires.len(),
        "evaluation_performed": false
    }))
}

pub(super) fn inspect(path: &Path) -> Result<Json, CliError> {
    let project = load(path)?;
    let mut incoming: BTreeMap<(NodeId, &str), PortRef> = BTreeMap::new();
    let mut outgoing: BTreeMap<PortRef, usize> = BTreeMap::new();
    let wires: Vec<_> = project
        .wires
        .iter()
        .map(|wire| {
            incoming.insert((wire.to, wire.input.as_str()), wire.from);
            *outgoing.entry(wire.from).or_default() += 1;
            json!({
                "from": endpoint(wire.from),
                "to": wire.to.to_string(),
                "input": wire.input
            })
        })
        .collect();
    let nodes: Vec<_> = project
        .project
        .graph
        .nodes
        .iter()
        .map(|node| {
            let inputs: Vec<_> = node
                .kind
                .spec()
                .inputs
                .iter()
                .map(|input| {
                    json!({
                        "id": input.key,
                        "label": input.label,
                        "type": input.kind,
                        "source": incoming.get(&(node.id, input.key)).copied().map(endpoint)
                    })
                })
                .collect();
            let outputs: Vec<_> = declared_outputs(node.kind)
                .iter()
                .map(|port| {
                    let source = PortRef {
                        node: node.id,
                        port: port.id,
                    };
                    json!({
                        "id": port.id,
                        "label": port.label,
                        "type": port.kind,
                        "connection_count": outgoing.get(&source).copied().unwrap_or(0)
                    })
                })
                .collect();
            json!({
                "node_id": node.id.to_string(),
                "kind": node.kind,
                "name": node.name,
                "disabled": node.off,
                "baked": node.baked.is_some(),
                "untrusted_graph_allowed": graph_api::permitted(node.kind),
                "inputs": inputs,
                "outputs": outputs
            })
        })
        .collect();
    Ok(json!({
        "port_schema_version": PORT_SCHEMA_VERSION,
        "graph_mode": "experimental_port_project",
        "ordered_fan_in": false,
        "evaluation_performed": false,
        "nodes": nodes,
        "wires": wires
    }))
}

fn port_tree_summary(tree: &Tree) -> Json {
    let mut summary = tree_summary(tree);
    let branches: Vec<_> = tree
        .branches
        .iter()
        .take(PREVIEW_ITEMS)
        .map(|(path, items)| json!({"path": path, "item_count": items.len()}))
        .collect();
    summary["branch_preview"] = json!(branches);
    summary["branch_preview_truncated"] = json!(tree.branches.len() > PREVIEW_ITEMS);
    summary
}

pub(super) fn evaluate(path: &Path, budget: Option<Duration>) -> Result<Json, CliError> {
    evaluate_report(path, budget, None)
}

pub(super) fn evaluate_one(
    path: &Path,
    node: &OsStr,
    port: &OsStr,
    budget: Option<Duration>,
) -> Result<Json, CliError> {
    fn unsigned<T: std::str::FromStr>(input: &OsStr, label: &str) -> Result<T, CliError> {
        input
            .to_str()
            .filter(|text| {
                !text.is_empty()
                    && (text.len() == 1 || !text.starts_with('0'))
                    && text.bytes().all(|byte| byte.is_ascii_digit())
            })
            .and_then(|text| text.parse().ok())
            .ok_or_else(|| {
                problem(
                    "usage",
                    format!("Invalid {label}: expected a canonical unsigned decimal ID."),
                )
            })
    }
    let endpoint = PortRef {
        node: unsigned(node, "NODE_ID (u64)")?,
        port: unsigned(port, "PORT_ID (u32)")?,
    };
    evaluate_report(path, budget, Some(endpoint))
}

fn evaluate_report(
    path: &Path,
    budget: Option<Duration>,
    selected: Option<PortRef>,
) -> Result<Json, CliError> {
    let project = load(path)?;
    let requested: Vec<_> = if let Some(endpoint) = selected {
        // An invalid endpoint has no report row, even if the requested
        // evaluation budget is already exhausted.
        let node = project
            .project
            .graph
            .node(endpoint.node)
            .ok_or_else(|| problem("invalid_graph", "unknown source node"))?;
        if !declared_outputs(node.kind)
            .iter()
            .any(|output| output.id == endpoint.port)
        {
            return Err(problem("invalid_graph", "unknown source output port"));
        }
        vec![endpoint]
    } else {
        project
            .project
            .graph
            .nodes
            .iter()
            .flat_map(|node| {
                declared_outputs(node.kind)
                    .into_iter()
                    .map(move |port| PortRef {
                        node: node.id,
                        port: port.id,
                    })
            })
            .collect()
    };
    let start = Instant::now();
    let expired = || budget.is_some_and(|limit| start.elapsed() >= limit);
    let evaluation = if selected.is_some() {
        PortDemandEvaluator::default().evaluate_safe(&project, &requested, &expired)
    } else {
        PortEvaluator::default().evaluate_safe(&project, &requested, &expired)
    };
    let result = evaluation.map_err(|message| problem("invalid_graph", message))?;
    let timed_out = expired();
    let mut errors = Vec::new();
    let mut outputs = Vec::with_capacity(requested.len());
    for node in &project.project.graph.nodes {
        if selected.is_some_and(|endpoint| endpoint.node != node.id) {
            continue;
        }
        for port in declared_outputs(node.kind) {
            let source = PortRef {
                node: node.id,
                port: port.id,
            };
            if selected.is_some_and(|endpoint| endpoint != source) {
                continue;
            }
            let mut entry = json!({
                "endpoint": endpoint(source),
                "kind": node.kind,
                "label": port.label,
                "type": port.kind,
                "elapsed_ms": result.timings.get(&source).map(|timing| timing.elapsed_ms)
            });
            let failure = match result.outputs.get(&source) {
                Some(Ok(tree)) => {
                    entry["status"] = json!("ok");
                    entry["data"] = port_tree_summary(tree);
                    None
                }
                Some(Err(message)) => Some(message.as_str()),
                None if result.cancelled || timed_out => {
                    entry["status"] = json!("not_evaluated");
                    None
                }
                None => Some("No evaluation result was produced for this output."),
            };
            if let Some(message) = failure {
                let message: String = message.chars().take(MAX_ERROR_CHARS).collect();
                entry["status"] = json!("error");
                entry["message"] = json!(message);
                errors.push(json!({
                    "node_id": node.id.to_string(),
                    "port_id": port.id,
                    "message": message
                }));
            }
            outputs.push(entry);
        }
    }
    let report = json!({
        "port_schema_version": PORT_SCHEMA_VERSION,
        "graph_mode": "experimental_port_project",
        "requested_outputs": requested.len(),
        "computed": result.computed,
        "cached": result.cached,
        "cancelled": result.cancelled,
        "timed_out": timed_out,
        "preview_limit_per_output": PREVIEW_ITEMS,
        "outputs": outputs
    });
    if timed_out || result.cancelled || !errors.is_empty() {
        let (code, message) = if timed_out {
            (
                "evaluation_timeout",
                "Port evaluation exceeded its time budget.",
            )
        } else if result.cancelled {
            ("evaluation_cancelled", "Port evaluation was cancelled.")
        } else {
            (
                "evaluation_failed",
                "One or more outputs failed evaluation.",
            )
        };
        let mut error = problem(code, message);
        error.nodes = errors;
        error.port_evaluation = Some(Box::new(report));
        return Err(error);
    }
    Ok(report)
}
