//! Selected-value query; same report API as the GUI.
use super::{CliError, load_project, node_problem, problem, read_request_bytes};
use nodes::graph_api;
use nodes::quality_report::{self, Settings};
use serde_json::{Value as Json, json};
use std::ffi::OsString;
use std::path::Path;
use std::time::{Duration, Instant};

pub(super) fn run(args: &[OsString]) -> Result<Json, CliError> {
    if args.len() != 5 && args.len() != 7 {
        return Err(problem(
            "usage",
            "quality PROJECT.morph NODE_ID PATH_JSON INDEX SETTINGS.json|- [--timeout-ms MS]",
        ));
    }
    let node_id = args[1]
        .to_str()
        .and_then(|v| v.parse::<u64>().ok())
        .ok_or_else(|| problem("usage", "Invalid NODE_ID."))?;
    let path = args[2]
        .to_str()
        .and_then(|v| serde_json::from_str::<Vec<u32>>(v).ok())
        .ok_or_else(|| problem("usage", "PATH_JSON must be an unsigned integer array."))?;
    let index = args[3]
        .to_str()
        .and_then(|v| v.parse::<usize>().ok())
        .ok_or_else(|| problem("usage", "Invalid INDEX."))?;
    let settings: Settings = if args[4] == "-" {
        Settings::default()
    } else {
        serde_json::from_slice(&read_request_bytes(Path::new(&args[4]))?)
            .map_err(|e| problem("invalid_settings", e.to_string()))?
    };
    settings
        .validate()
        .map_err(|e| problem("invalid_settings", e))?;
    let milliseconds = if args.len() == 7 {
        if args[5] != "--timeout-ms" {
            return Err(problem("usage", "Expected --timeout-ms MS."));
        }
        args[6]
            .to_str()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|v| *v <= 60_000)
            .ok_or_else(|| problem("usage", "Timeout must be 0 to 60000 ms."))?
    } else {
        10_000
    };
    let project = load_project(Path::new(&args[0]))?;
    let node = project
        .graph
        .nodes
        .iter()
        .find(|n| n.id == node_id)
        .ok_or_else(|| node_problem("missing_node", node_id, "Node not found."))?;
    if node.off {
        return Err(node_problem("disabled_node", node_id, "Node is disabled."));
    }
    let start = Instant::now();
    let expired = || start.elapsed() >= Duration::from_millis(milliseconds);
    let evaluation =
        graph_api::evaluate(&project.graph, &expired).map_err(|e| problem("invalid_graph", e))?;
    if evaluation.cancelled || expired() {
        return Err(problem(
            "evaluation_timeout",
            "No current evaluation result.",
        ));
    }
    let tree = evaluation
        .outputs
        .get(&node_id)
        .ok_or_else(|| node_problem("missing_output", node_id, "Node has no output."))?
        .as_ref()
        .map_err(|e| node_problem("evaluation_failed", node_id, e))?;
    let value = tree
        .branches
        .get(&path)
        .and_then(|items| items.get(index))
        .ok_or_else(|| node_problem("missing_value", node_id, "Branch or item not found."))?;
    let report = quality_report::inspect(value, settings, &expired)
        .map_err(|e| problem("quality_failed", e))?;
    Ok(json!({
        "node_id": node_id,
        "path": path,
        "index": index,
        "other_node_errors": evaluation.outputs.iter().filter(|(id, v)| **id != node_id && v.is_err()).count(),
        "quality": report,
        "text": report.to_text()
    }))
}
