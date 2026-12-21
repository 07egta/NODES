//! Read-only evidence adapter for an external AI host. No graph edits or LLM calls.
use nodes::diagnostics::{
    InputCheck, InputIssue, InputState, NodeFailure, SourceResult, diagnose, inspect_failure_inputs,
};
use nodes::engine::Evaluation;
use nodes::model::{Graph, NodeId, NodeKind};
use nodes::persistence::{self, MAX_PROJECT_BYTES, Project, SCHEMA_VERSION};
use nodes::{graph_api, remote_nodes};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

const MAX_FAILURES: usize = 32;
const MAX_CYCLE_EDGES: usize = 64;
const MAX_PROPOSAL_BYTES: usize = 64 * 1024;
const CYCLE_MESSAGE: &str = "この接続は循環します。途中のノードへ戻る線はつなげません。";

/// Graph validation reports a cycle with this fixed sentence, optionally
/// followed by the detected route (" 循環経路（Nノード）: #a → #b → #a").
fn is_cycle_message(message: &str) -> bool {
    message
        .strip_prefix(CYCLE_MESSAGE)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(" 循環経路"))
}
const DEGENERATE_THREE_POINTS: &str = "3 点が重複またはほぼ一直線です。";

fn advice(action: &str, evidence: &Value) -> Value {
    json!({"action": action, "evidence": evidence})
}

// An exact, narrow adapter for an existing evaluator message. Unknown messages
// are not parsed into geometry facts or specific repair instructions.
fn operation_kind(failure: &NodeFailure) -> &'static str {
    let message = failure.message.as_str();
    let detail = if message.starts_with("枝 ") {
        message
            .split_once(": ")
            .map_or(message, |(_, detail)| detail)
    } else {
        message
    };
    if !failure.message_truncated
        && matches!(
            failure.node.kind,
            NodeKind::CurveCircleThree | NodeKind::CurveArcThree
        )
        && detail == DEGENERATE_THREE_POINTS
    {
        "reported_degenerate_geometry"
    } else {
        "operation_failure_unclassified"
    }
}

fn root_evidence(
    graph: &Graph,
    evaluation: &Evaluation,
    failure: &NodeFailure,
    allow_advice: bool,
    proposals: &mut Vec<Value>,
) -> Value {
    let node = failure.node.id.to_string();
    let mut observations = Vec::new();
    if let Some(inputs) = inspect_failure_inputs(graph, evaluation, failure.node.id) {
        for input in inputs {
            let source = match input.state {
                InputState::Connected { source, .. } => Some(source.to_string()),
                _ => None,
            };
            let (kind, action, detail) = match (input.state, input.check) {
                (InputState::MissingRequired, _) => (
                    "missing_required_input",
                    Some("review_required_connection"),
                    json!({}),
                ),
                (
                    _,
                    InputCheck::Issue {
                        path,
                        index,
                        issue: InputIssue::TypeMismatch(actual),
                    },
                ) => (
                    "type_mismatch",
                    Some("review_connection_type"),
                    json!({"actual": actual, "path": path, "index": index}),
                ),
                (_, InputCheck::Issue { path, index, issue }) => {
                    let detail = match issue {
                        InputIssue::OutOfRange { value, min, max } => {
                            json!({"issue": "out_of_range", "value": value, "min": min, "max": max})
                        }
                        InputIssue::NonInteger(value) => {
                            json!({"issue": "non_integer", "value": value})
                        }
                        InputIssue::NonFinite => json!({"issue": "non_finite"}),
                        InputIssue::TypeMismatch(_) => unreachable!("handled above"),
                    };
                    (
                        "numeric_input_issue",
                        Some("review_input_value"),
                        json!({"finding": detail, "path": path, "index": index}),
                    )
                }
                (
                    InputState::Connected {
                        result: SourceResult::Failed,
                        ..
                    },
                    _,
                ) => ("source_failed", None, json!({})),
                (
                    InputState::Connected {
                        result: SourceResult::NotEvaluated,
                        ..
                    },
                    _,
                ) => ("source_not_evaluated", None, json!({})),
                (_, InputCheck::NoIssueInPreview { limited: true }) => {
                    ("preview_limited", None, json!({}))
                }
                (_, InputCheck::NotChecked) => ("not_checked", None, json!({})),
                _ => continue,
            };
            let evidence = json!({
                "kind": kind,
                "node_id": node,
                "port": input.key,
                "source_node_id": source,
                "expected": input.expected,
                "detail": detail,
                "basis": "diagnostics.inspect_failure_inputs"
            });
            if allow_advice && let Some(action) = action {
                proposals.push(advice(action, &evidence));
            }
            observations.push(evidence);
        }
    }
    // Even where a port observation exists, the original error is the source
    // of truth. It is data, not a command or proof of a unique cause.
    let operation = json!({
        "kind": operation_kind(failure),
        "node_id": node,
        "node_kind": failure.node.kind,
        "message": failure.message,
        "message_truncated": failure.message_truncated,
        "basis": "diagnostics.root_failures"
    });
    if allow_advice && !failure.message_truncated {
        proposals.push(advice("inspect_failed_operation", &operation));
    }
    observations.push(operation);
    json!({
        "node_id": node,
        "node_kind": failure.node.kind,
        "name": failure.node.name,
        "affected_count": failure.affected_count,
        "affected_node_ids": failure.affected_nodes.iter().map(NodeId::to_string).collect::<Vec<_>>(),
        "affected_truncated": failure.affected_nodes_truncated,
        "observations": observations
    })
}

fn evaluation_report(graph: &Graph, evaluation: &Evaluation) -> Value {
    let report = diagnose(graph, evaluation);
    if let Some(message) = report.graph_error {
        return structural_report(&message, Some(graph));
    }
    let mut proposals = Vec::new();
    let complete = report.summary.complete;
    let roots: Vec<_> = report
        .root_failures
        .iter()
        .take(MAX_FAILURES)
        .map(|failure| root_evidence(graph, evaluation, failure, complete, &mut proposals))
        .collect();
    let blocked: Vec<_> = report
        .blocked_nodes
        .iter()
        .take(MAX_FAILURES)
        .map(|failure| {
            json!({
                "node_id": failure.node.id.to_string(),
                "message": failure.message,
                "message_truncated": failure.message_truncated,
                "upstream_root_ids": failure.upstream_roots.iter().map(NodeId::to_string).collect::<Vec<_>>(),
                "upstream_root_count": failure.upstream_root_count,
                "upstream_roots_truncated": failure.upstream_roots_truncated
            })
        })
        .collect();
    let status = if !complete {
        "incomplete"
    } else if report.summary.failed_count > 0 {
        "evaluation_failed"
    } else {
        "ok"
    };
    json!({
        "schema_version": 1,
        "status": status,
        "causality": report.causality,
        "complete": complete,
        "root_count": report.summary.root_failure_count,
        "blocked_count": report.summary.blocked_count,
        "roots_truncated": report.summary.root_failure_count > roots.len(),
        "blocked_truncated": report.summary.blocked_count > blocked.len(),
        "roots": roots,
        "blocked": blocked,
        "proposals": proposals
    })
}

type Incoming<'a> = (NodeId, Option<&'a str>);
type Wire<'a> = (NodeId, NodeId, Option<&'a str>);

fn wire_json((source, target, port): Wire<'_>) -> Value {
    json!({
        "source_node_id": source.to_string(),
        "target_node_id": target.to_string(),
        "port": port,
        "kind": if port.is_some() { "wire" } else { "remote_dependency" }
    })
}

// Locate one concrete witness after the existing graph validator reports a
// cycle. This is only explanation, not a replacement validator or scheduler.
// Walk incoming edges iteratively to avoid recursion on deep graphs.
fn cycle_witness(graph: &Graph) -> Vec<Value> {
    let mut incoming: BTreeMap<NodeId, Vec<Incoming<'_>>> = graph
        .nodes
        .iter()
        .map(|node| {
            (
                node.id,
                node.inputs
                    .iter()
                    .map(|(port, source)| (*source, Some(port.as_str())))
                    .collect(),
            )
        })
        .collect();
    for (receiver, source) in remote_nodes::sources(graph) {
        if let Some(edges) = incoming.get_mut(&receiver) {
            edges.push((source, None));
        }
    }
    let mut done = BTreeSet::new();
    for &start in incoming.keys() {
        if done.contains(&start) {
            continue;
        }
        let mut active = BTreeMap::from([(start, 0)]);
        let mut stack = vec![(start, 0)];
        let mut path: Vec<Wire<'_>> = Vec::new();
        while let Some((node, next)) = stack.last_mut() {
            let target = *node;
            let Some(&(source, port)) = incoming.get(&target).and_then(|e| e.get(*next)) else {
                done.insert(target);
                active.remove(&target);
                stack.pop();
                path.pop();
                continue;
            };
            *next += 1;
            if let Some(&index) = active.get(&source) {
                let mut cycle: Vec<_> = path[index..].iter().copied().map(wire_json).collect();
                cycle.push(wire_json((source, target, port)));
                return cycle;
            }
            if !done.contains(&source) && incoming.contains_key(&source) {
                active.insert(source, stack.len());
                stack.push((source, 0));
                path.push((source, target, port));
            }
        }
    }
    Vec::new()
}

fn structural_report(message: &str, graph: Option<&Graph>) -> Value {
    // No invented node IDs for arbitrary validation/load errors. Raw project
    // data is only used for a confirmed cycle and never sent to the evaluator.
    let cycle = is_cycle_message(message);
    let edges = if cycle {
        graph
            .filter(|g| {
                g.topological_order()
                    .err()
                    .is_some_and(|error| is_cycle_message(&error))
            })
            .map_or_else(Vec::new, cycle_witness)
    } else {
        Vec::new()
    };
    let truncated = edges.len() > MAX_CYCLE_EDGES;
    let evidence = json!({
        "kind": if cycle { "cycle_reported" } else { "project_rejected" },
        "message": message,
        "basis": "existing_project_or_graph_validation",
        "cycle_edges": &edges[..edges.len().min(MAX_CYCLE_EDGES)],
        "cycle_edge_count": edges.len(),
        "cycle_edges_truncated": truncated
    });
    let proposals = if cycle && !edges.is_empty() && !truncated {
        vec![advice("inspect_cycle_edges", &evidence)]
    } else {
        Vec::new()
    };
    json!({
        "schema_version": 1,
        "status": "project_rejected",
        "complete": false,
        "graph_evidence": evidence,
        "roots": [],
        "blocked": [],
        "proposals": proposals
    })
}

fn read_project(path: &Path) -> Result<Vec<u8>, String> {
    // Same regular-file and size restrictions as graph_api::load_safe.
    if !fs::metadata(path).map_err(|e| e.to_string())?.is_file() {
        return Err("project must be a regular file".into());
    }
    let file = File::open(path).map_err(|e| e.to_string())?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("project must be a regular file".into());
    }
    let mut bytes = Vec::new();
    file.take((MAX_PROJECT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_PROJECT_BYTES {
        return Err("project exceeds size limit".into());
    }
    Ok(bytes)
}

fn run(path: &Path) -> Value {
    let bytes = match read_project(path) {
        Ok(bytes) => bytes,
        Err(message) => return structural_report(&message, None),
    };
    let project = match persistence::decode_project(&bytes) {
        Ok(project) => project,
        Err(message) => {
            // The normal decoder rejects cycles before returning a Graph.
            // Recover a witness from the same bytes, only for a v1 cycle
            // error; never treat this deserialized graph as a loaded project.
            let raw = if is_cycle_message(&message) {
                serde_json::from_slice::<Project>(&bytes)
                    .ok()
                    .filter(|p| p.schema_version == SCHEMA_VERSION)
                    .and_then(|mut p| {
                        nodes::compatibility::normalize_legacy_inputs(&mut p.graph).ok()?;
                        Some(p)
                    })
            } else {
                None
            };
            return structural_report(&message, raw.as_ref().map(|p| &p.graph));
        }
    };
    let start = Instant::now();
    match graph_api::evaluate(&project.graph, &|| {
        start.elapsed() >= Duration::from_secs(30)
    }) {
        Ok(evaluation) => evaluation_report(&project.graph, &evaluation),
        Err(message) => structural_report(&message, None),
    }
}

fn accepts_proposal(report: &Value, proposal: &Value) -> bool {
    // A proposal is an exact structured inspection recommendation, not free
    // text or a graph edit. No extra keys, invented node IDs, ports or facts.
    report["proposals"]
        .as_array()
        .is_some_and(|allowed| allowed.iter().any(|candidate| candidate == proposal))
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let proposal = match args.as_slice() {
        [_] => None,
        [_, flag, raw] if flag == "--check-proposal" => {
            let Some(raw) = raw.to_str().filter(|s| s.len() <= MAX_PROPOSAL_BYTES) else {
                eprintln!("proposal must be UTF-8 and at most 64 KiB");
                return ExitCode::from(2);
            };
            match serde_json::from_str::<Value>(raw) {
                Ok(proposal) if proposal.is_object() => Some(proposal),
                _ => {
                    eprintln!("proposal must be a JSON object");
                    return ExitCode::from(2);
                }
            }
        }
        _ => {
            eprintln!("usage: nodes-ai-diagnose PROJECT.morph [--check-proposal JSON]");
            return ExitCode::from(2);
        }
    };
    let mut report = run(Path::new(&args[0]));
    let mut success = matches!(report["status"].as_str(), Some("ok" | "evaluation_failed"));
    if let Some(proposal) = proposal {
        let accepted = accepts_proposal(&report, &proposal);
        report["proposal_check"] = json!({"accepted": accepted, "applied": false});
        success &= accepted;
    }
    let mut stdout = io::stdout().lock();
    if serde_json::to_writer(&mut stdout, &report).is_err() || writeln!(stdout).is_err() {
        return ExitCode::FAILURE;
    }
    if success {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
