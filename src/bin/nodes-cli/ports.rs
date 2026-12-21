//! CLI adapters for the existing experimental typed endpoint API.
use super::{
    CliError, MAX_ERROR_CHARS, PREVIEW_ITEMS, load_project, problem, protect_input, tree_summary,
};
use nodes::graph_api;
use nodes::model::{NodeId, Tree};
use nodes::multi_port::{
    PORT_SCHEMA_VERSION, PortEvaluator, PortProject, PortRef, declared_outputs,
};
use nodes::persistence;
use serde_json::{Value as Json, json};
use std::collections::{BTreeMap, BTreeSet};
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

fn v3_port_tree_summary(tree: &Tree) -> Json {
    let mut summary = port_tree_summary(tree);
    // Keep locations aligned with the flat preview even when early branches
    // are empty or their later paths are outside the branch-preview limit.
    let locations: Vec<_> = tree
        .branches
        .iter()
        .flat_map(|(path, items)| (0..items.len()).map(move |item_index| (path, item_index)))
        .take(PREVIEW_ITEMS)
        .map(|(path, item_index)| json!({"path": path, "item_index": item_index}))
        .collect();
    summary["preview_locations"] = json!(locations);
    summary
}

pub(super) fn evaluate(path: &Path, budget: Option<Duration>) -> Result<Json, CliError> {
    let project = load(path)?;
    let requested: Vec<_> = project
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
        .collect();
    let start = Instant::now();
    let expired = || budget.is_some_and(|limit| start.elapsed() >= limit);
    let result = PortEvaluator::default()
        .evaluate_safe(&project, &requested, &expired)
        .map_err(|message| problem("invalid_graph", message))?;
    let timed_out = expired();
    let mut errors = Vec::new();
    let mut outputs = Vec::with_capacity(requested.len());
    for node in &project.project.graph.nodes {
        for port in declared_outputs(node.kind) {
            let source = PortRef {
                node: node.id,
                port: port.id,
            };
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

const MAX_V3_REQUESTED: usize = 32;
const MAX_V3_ENDPOINT_BYTES: usize = MAX_V3_REQUESTED * (20 + 1 + 10 + 1);

fn v3_endpoints(input: &OsStr) -> Result<Vec<PortRef>, CliError> {
    let detail = || {
        problem(
            "usage",
            "Use 1–32 distinct NODE_ID:PORT_ID endpoints separated by commas.",
        )
    };
    let raw = input
        .to_str()
        .filter(|s| !s.is_empty() && s.len() <= MAX_V3_ENDPOINT_BYTES)
        .ok_or_else(detail)?;
    let decimal = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let (mut ordered, mut seen) = (Vec::new(), BTreeSet::new());
    for field in raw.split(',') {
        if ordered.len() == MAX_V3_REQUESTED {
            return Err(detail());
        }
        let (node, port) = field.split_once(':').ok_or_else(detail)?;
        if !decimal(node) || !decimal(port) {
            return Err(detail());
        }
        let source = PortRef {
            node: node.parse().map_err(|_| detail())?,
            port: port.parse().map_err(|_| detail())?,
        };
        if !seen.insert(source) {
            return Err(detail());
        }
        ordered.push(source);
    }
    Ok(ordered)
}

/// Explicitly requested stable V3 ports. This route never saves and must
/// not broaden the ordinary/legacy tagged commands.
pub(super) fn evaluate_v3(
    path: &Path,
    raw: &OsStr,
    budget: Option<Duration>,
) -> Result<Json, CliError> {
    use nodes::engine::port_eval::signed_list_runtime::evaluate_signed_list_snapshot;
    let requested = v3_endpoints(raw)?;
    let file = persistence::ports::native::open_v3_read_only(path)
        .map_err(|message| problem("invalid_project", message))?;
    let start = Instant::now();
    let expired = || budget.is_some_and(|limit| start.elapsed() >= limit);
    let time_error = || {
        problem(
            "evaluation_timeout",
            "Port evaluation exceeded its time budget.",
        )
    };
    let result =
        evaluate_signed_list_snapshot(&file.graph, &requested, &expired).map_err(|message| {
            if expired() {
                time_error()
            } else {
                problem("invalid_graph", message)
            }
        })?;
    let timed_out = expired();
    let cancelled = result.cancelled;
    let mut outputs = Vec::with_capacity(requested.len());
    let mut errors = Vec::new();
    for source in requested.iter().copied() {
        let mut entry = json!({ "endpoint": endpoint(source) });
        let message = match result.outputs.get(&source) {
            Some(Ok(tree)) => {
                entry["status"] = json!("ok");
                entry["data"] = v3_port_tree_summary(tree);
                None
            }
            Some(Err(error)) => Some(error.as_str()),
            None if timed_out || cancelled => {
                entry["status"] = json!("not_evaluated");
                None
            }
            None => Some("No evaluation result was produced for this endpoint."),
        };
        if let Some(message) = message {
            let message: String = message.chars().take(MAX_ERROR_CHARS).collect();
            entry["status"] = json!("error");
            entry["message"] = json!(message);
            errors.push(json!({"node_id": source.node.to_string(), "port_id": source.port, "message": message}));
        }
        outputs.push(entry);
    }
    let report = json!({
        "port_schema_version": 3,
        "graph_mode": "native_v3_signed_list_subset",
        "requested_outputs": requested.len(),
        "computed_nodes": result.computed_nodes,
        "computed_ports": result.computed_ports,
        "cancelled": cancelled,
        "timed_out": timed_out,
        "preview_limit_per_output": PREVIEW_ITEMS,
        "outputs": outputs
    });
    if timed_out || cancelled || !errors.is_empty() {
        let mut error = if timed_out {
            time_error()
        } else if cancelled {
            problem("evaluation_cancelled", "Port evaluation was cancelled.")
        } else {
            problem(
                "evaluation_failed",
                "One or more requested outputs failed evaluation.",
            )
        };
        error.nodes = errors;
        error.port_evaluation = Some(Box::new(report));
        return Err(error);
    }
    Ok(report)
}

#[cfg(test)]
mod v3_readonly_tests {
    use super::*;
    use nodes::model::{Graph, NodeKind, Value};
    use nodes::multi_port::{list_item, native_file::NativePortProject};
    use std::fs;

    #[test]
    fn signed_port_command_evaluates_saved_v3_read_only_and_rejects_legacy() {
        struct Scratch(std::path::PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let scratch = Scratch(std::env::temp_dir().join(format!(
            "nodes-v3-command-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        )));
        fs::create_dir(&scratch.0).unwrap();
        let path = scratch.0.join("符号付き.morph");
        let legacy_path = scratch.0.join("旧作品.morph");
        let make = |path: &Path, index: f64| {
            let mut graph = Graph::default();
            let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
            let item = graph.add(NodeKind::ListItem, [120., 0.]).unwrap();
            graph
                .bake_node(
                    source,
                    &Tree {
                        branches: BTreeMap::from([(
                            vec![7],
                            vec![
                                Value::Number(10.0),
                                Value::Number(20.0),
                                Value::Number(30.0),
                            ],
                        )]),
                    },
                )
                .unwrap();
            let params = &mut graph.node_mut(item).unwrap().params;
            params.insert("index".into(), index);
            params.insert("wrap".into(), 0.);
            let mut v3 =
                NativePortProject::from_legacy(persistence::Project::new("符号付き", graph))
                    .unwrap();
            assert!(list_item::resize(&mut v3.graph, item, (0, 0), (1, 1)).unwrap());
            v3.graph
                .connect(PortRef::primary(source), item, "list")
                .unwrap();
            persistence::ports::native::save_copy(path, &v3).unwrap();
            item
        };
        let item = make(&path, 1.);
        let before = fs::read(&path).unwrap();
        let minus = list_item::port_id(-1).unwrap();
        let plus = list_item::port_id(1).unwrap();
        let endpoints = format!("{item}:{minus},{item}:{plus}");
        let args = [path.as_os_str().to_os_string(), endpoints.into()];
        let report = super::super::run("port-evaluate-v3", &args).unwrap();
        let outputs = report["outputs"].as_array().unwrap();
        assert_eq!(report["requested_outputs"], 2);
        for (index, (port, expected)) in [(minus, 10.0), (plus, 30.0)].into_iter().enumerate() {
            assert_eq!(
                outputs[index]["endpoint"],
                endpoint(PortRef { node: item, port })
            );
            assert_eq!(outputs[index]["status"], "ok");
            assert_eq!(outputs[index]["data"]["branch_count"], 1);
            assert_eq!(
                outputs[index]["data"]["branch_preview"][0]["path"],
                json!([7])
            );
            assert_eq!(outputs[index]["data"]["preview"][0]["value"], expected);
        }
        assert_eq!(fs::read(&path).unwrap(), before);
        let mut timed_args = args.to_vec();
        timed_args.extend(["--timeout-ms".into(), "0".into()]);
        assert_eq!(
            super::super::run("port-evaluate-v3", &timed_args)
                .unwrap_err()
                .code,
            "evaluation_timeout"
        );
        persistence::save(
            &legacy_path,
            &persistence::Project::new("旧作品", Graph::default()),
        )
        .unwrap();
        let legacy_args = [
            legacy_path.as_os_str().to_os_string(),
            format!("{item}:{plus}").into(),
        ];
        assert_eq!(
            super::super::run("port-evaluate-v3", &legacy_args)
                .unwrap_err()
                .code,
            "invalid_project"
        );
        assert!(v3_endpoints(OsStr::new("1:0,1:0")).is_err());
        assert!(v3_endpoints(OsStr::new("1:4294967296")).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);

        // One signed lane may fail without dropping a successful sibling.
        let partial = scratch.0.join("一部エラー.morph");
        let item = make(&partial, 0.);
        let partial_before = fs::read(&partial).unwrap();
        let partial_args = [
            partial.as_os_str().to_os_string(),
            format!("{item}:{minus},{item}:{plus}").into(),
        ];
        let err = super::super::run("port-evaluate-v3", &partial_args).unwrap_err();
        assert_eq!(err.code, "evaluation_failed");
        let partial_report = err.port_evaluation.unwrap();
        assert_eq!(partial_report["outputs"][0]["status"], "error");
        assert_eq!(partial_report["outputs"][1]["status"], "ok");
        assert_eq!(
            partial_report["outputs"][1]["data"]["preview"][0]["value"],
            20.0
        );
        assert_eq!(fs::read(&partial).unwrap(), partial_before);
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 3);
    }
}
