//! Offline console entry point. Keep the Windows console subsystem default:
//! the separate NODES GUI binary intentionally uses the Windows GUI subsystem.
#[path = "nodes_ai_files/mod.rs"]
mod ai_files;

use nodes::cad_command::Invocation;
use nodes::compute::{self, AcceleratorFailure, Backend, ComputeError, ComputeMode, Vector};
use nodes::compute_wgpu::WgpuVectorAccelerator;
use nodes::diagnostics::{self, DiagnosticReport};
use nodes::engine::Evaluation;
use nodes::ghx;
use nodes::graph_api::{self, Request, capabilities};
use nodes::model::{NodeKind, Tree, Value};
use nodes::node_package::Package;
use nodes::persistence::{self, Project};
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

mod nodes_cli_quality;
#[path = "nodes-cli/ports.rs"]
mod ports;
mod scan_report;
#[path = "nodes_workflow/mod.rs"]
mod workflow;

const CLI_VERSION: u32 = 1;
// The graph API independently enforces the same request limit.
const MAX_REQUEST_BYTES: usize = 1024 * 1024;
const PREVIEW_ITEMS: usize = 8;
const MAX_ERROR_CHARS: usize = 2048;
const HELP: &str = "\
NODES offline console CLI
Usage:
  nodes-cli version (or --version)
  nodes-cli catalog
  nodes-cli capabilities
  nodes-cli capability-apply PROJECT.morph REQUEST.json OUTPUT.morph
  nodes-cli port-edit TAGGED.morph REQUEST.json OUTPUT.morph
  nodes-cli port-migrate PROJECT.morph TAGGED.morph
  nodes-cli port-inspect TAGGED.morph
  nodes-cli port-evaluate TAGGED.morph
  nodes-cli port-evaluate-v3 V3.morph NODE_ID:PORT_ID[,NODE_ID:PORT_ID...]
  nodes-cli cad PROJECT.morph REQUEST.json OUTPUT.stl
  nodes-cli files load|create|save|apply|import|export ... (host-scoped workspace)
  nodes-cli validate PROJECT.morph
  nodes-cli evaluate PROJECT.morph
  nodes-cli diagnose PROJECT.morph
  nodes-cli diff BEFORE.morph AFTER.morph
  nodes-cli diff-content BEFORE.morph AFTER.morph
  nodes-cli collab-review BASE.morph OURS.morph THEIRS.morph
  nodes-cli collab-merge BASE.morph OURS.morph THEIRS.morph RESOLUTIONS.json NEW_DIRECTORY
  nodes-cli build REQUEST.json OUTPUT.morph
  nodes-cli apply PROJECT.morph REQUEST.json OUTPUT.morph
  nodes-cli cad-preview PROJECT.morph REQUEST.json|REQUEST.cadcmd
  nodes-cli cad-apply PROJECT.morph REQUEST.json|REQUEST.cadcmd OUTPUT.morph
  nodes-cli export-stl PROJECT.morph OUTPUT.stl
  nodes-cli manufacturing-check PROJECT.morph
  nodes-cli step-bore-volume-range INPUT.step
  nodes-cli vector-add REQUEST.json <cpu|gpu>
  nodes-cli recognize-scan INPUT.xyz TOLERANCE
  nodes-cli site-analysis REQUEST.json OUTPUT.obj|OUTPUT.stl
  nodes-cli inspect-ghx INPUT.ghx REPORT.json
  nodes-cli migration-ghx INPUT.ghx REPORT.json
  nodes-cli convert-ghx INPUT.ghx OUTPUT.morph
  nodes-cli pack-part MANIFEST.json PART.morphpart OUTPUT.nodespkg
  nodes-cli inspect-package PACKAGE.nodespkg
  nodes-cli unpack-part PACKAGE.nodespkg OUTPUT.morphpart
  nodes-cli workflow WORKSPACE PLAN.json [--validate|--evaluate-only]
  nodes-cli quality PROJECT.morph NODE_ID PATH_JSON INDEX SETTINGS.json|- [--timeout-ms MS]
  nodes-cli table-convert INPUT.{csv,tsv,json,xlsx} OUTPUT.{csv,tsv,json,xlsx}
  nodes-cli table-import INPUT.{csv,tsv,json,xlsx} OUTPUT.morph
  nodes-cli table-import-skip-text INPUT.{csv,tsv,json,xlsx} OUTPUT.morph
  nodes-cli table-export PROJECT.morph NODE_ID OUTPUT.{csv,tsv,json,xlsx}
  nodes-cli tree-export PROJECT.morph NODE_ID OUTPUT.json
  nodes-cli tree-import INPUT.json OUTPUT.morph
  nodes-cli --help

Append --timeout-ms MILLISECONDS to evaluate, diagnose, build, apply, export-stl,
capability-apply, cad, cad-preview, cad-apply, port-evaluate, port-evaluate-v3, convert-ghx,
manufacturing-check or
site-analysis to limit cooperative graph evaluation (not file I/O).
recognize-scan also accepts --timeout-ms to limit cooperative scan processing.
Commands return one JSON document on stdout, including operational errors.
version reports the compiled Cargo app version, not the CLI/API protocol version.
A null release_channel means the executable alone does not verify its release channel.
Exit codes: 0 success, 1 project/evaluation/I/O failure, 2 invalid command usage.
validate checks structure and the restricted capability policy without evaluation.
diagnose evaluates once and reports root failure candidates and measured node costs.
diff compares native files without evaluating them; diff-content ignores presentation and metadata.
Legacy evaluation failures also include error.diagnostics; exit code remains 1.
Port commands use the experimental tagged format; port-evaluate reports each declared
output, including unconnected ports, with bounded tree previews and endpoint errors.
port-evaluate-v3 is read-only and supports up to 32 explicit stable endpoint IDs in
the signed List Item / Number / Reroute subset. V1 and V2 are not opened by this command.
collab-review reports three-way changes and conflicts; collab-merge requires revision-bound decisions.
collab-merge writes merged.morph only to a newly created directory; originals stay untouched.
build and apply evaluate every node before an atomic project save.
apply preserves project metadata and supports saving back to the input project.
cad-preview is read-only; cad-apply requires a different explicit .morph output.
export-stl and manufacturing-check require explicit, enabled, nonempty mesh Output nodes.
manufacturing-check returns read-only JSON and text, using the default 180 mm bed profile.
It does not certify printability or modify the project.
Scripts, expressions, imports, clusters and external plugins are unavailable for Graph API evaluation.
GHX inspection writes an inert report; conversion evaluates the supported scalar subset.
GHX migration reports retain unsupported objects and unverified replacement candidates.
Package commands inspect or copy data-only Cluster parts without evaluating them.
vector-add accepts two arrays of f32 vectors (lhs and rhs). The gpu mode checks
each result against the CPU and reports the backend that produced the output.
recognize-scan returns analytic face parameters, residual summaries and editable support geometry;
it does not reconstruct trim boundaries or automatically complete missing solids.
Request limit: 1 MiB. Project and GHX limit: 8 MiB. Parent output directories must exist.
";

#[derive(Debug)]
struct CliError {
    code: &'static str,
    message: String,
    nodes: Vec<Json>,
    diagnostics: Option<Box<DiagnosticReport>>,
    port_evaluation: Option<Box<Json>>,
}

fn problem(code: &'static str, message: impl AsRef<str>) -> CliError {
    CliError {
        code,
        message: message.as_ref().chars().take(MAX_ERROR_CHARS).collect(),
        nodes: Vec::new(),
        diagnostics: None,
        port_evaluation: None,
    }
}

fn node_problem(code: &'static str, node_id: u64, message: &str) -> CliError {
    let mut error = problem(code, message);
    error
        .nodes
        .push(json!({"node_id": node_id, "message": error.message}));
    error
}

fn load_project(path: &Path) -> Result<Project, CliError> {
    graph_api::load_safe(path).map_err(|message| problem("invalid_project", message))
}

fn read_request(path: &Path) -> Result<Request, CliError> {
    let bytes = read_request_bytes(path)?;
    graph_api::parse_request(&bytes).map_err(|message| problem("invalid_request", message))
}

fn read_request_bytes(path: &Path) -> Result<Vec<u8>, CliError> {
    let metadata = fs::metadata(path).map_err(|error| problem("request_io", error.to_string()))?;
    if !metadata.is_file() {
        return Err(problem(
            "invalid_request",
            "Request must be a regular file.",
        ));
    }
    if metadata.len() > MAX_REQUEST_BYTES as u64 {
        return Err(problem("request_size", "Request exceeds the 1 MiB limit."));
    }
    let file = File::open(path).map_err(|error| problem("request_io", error.to_string()))?;
    if !file
        .metadata()
        .map_err(|error| problem("request_io", error.to_string()))?
        .is_file()
    {
        return Err(problem(
            "invalid_request",
            "Request must be a regular file.",
        ));
    }
    let mut bytes = Vec::new();
    file.take((MAX_REQUEST_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| problem("request_io", error.to_string()))?;
    if bytes.len() > MAX_REQUEST_BYTES {
        return Err(problem("request_size", "Request exceeds the 1 MiB limit."));
    }
    // Some editors prepend a UTF-8 BOM to JSON. Count it toward the input limit,
    // then discard exactly one initial marker before either CLI parser sees it.
    const UTF8_BOM: &[u8] = b"\xef\xbb\xbf";
    if bytes.starts_with(UTF8_BOM) {
        drop(bytes.drain(..UTF8_BOM.len()));
    }
    Ok(bytes)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct VectorBatch {
    lhs: Vec<Vector>,
    rhs: Vec<Vector>,
}

fn vector_adapter_report(info: &wgpu::AdapterInfo) -> Json {
    let device_type = match info.device_type {
        wgpu::DeviceType::Other => "other",
        wgpu::DeviceType::IntegratedGpu => "integrated_gpu",
        wgpu::DeviceType::DiscreteGpu => "discrete_gpu",
        wgpu::DeviceType::VirtualGpu => "virtual_gpu",
        wgpu::DeviceType::Cpu => "cpu",
    };
    json!({
        "name": info.name,
        "software": info.device_type == wgpu::DeviceType::Cpu,
        "backend": info.backend.to_str(),
        "device_type": device_type,
        "driver": (!info.driver.is_empty()).then_some(info.driver.as_str()),
        "driver_info": (!info.driver_info.is_empty()).then_some(info.driver_info.as_str()),
    })
}

fn vector_add(path: &Path, mode: &OsStr) -> Result<Json, CliError> {
    let (mode, requested_mode) = match mode.to_str() {
        Some("cpu") => (ComputeMode::CpuOnly, "cpu"),
        Some("gpu") => (ComputeMode::PreferAccelerator, "gpu"),
        _ => return Err(problem("usage", "Expected cpu or gpu.")),
    };
    let batch: VectorBatch = serde_json::from_slice(&read_request_bytes(path)?)
        .map_err(|error| problem("invalid_request", error.to_string()))?;
    let mut accelerator = WgpuVectorAccelerator::default();
    let result = compute::add_vectors(
        &batch.lhs,
        &batch.rhs,
        mode,
        Some(&mut accelerator),
        &AtomicBool::new(false),
    )
    .map_err(|error| match error {
        ComputeError::LengthMismatch => {
            problem("vector_length_mismatch", "配列の長さをそろえてください。")
        }
        ComputeError::LimitExceeded => problem("vector_limit", "ベクトル数の上限を超えています。"),
        ComputeError::NonFiniteInput => {
            problem("vector_input", "f32で有限な成分を入力してください。")
        }
        ComputeError::NonFiniteResult => {
            problem("vector_result", "加算結果がf32の範囲を超えています。")
        }
        ComputeError::Cancelled => problem("vector_cancelled", "ベクトル演算を中止しました。"),
    })?;
    let (backend, fallback) = match result.backend {
        Backend::CpuForced => ("cpu", None),
        Backend::CpuUnavailable => ("cpu_fallback", Some("unavailable")),
        Backend::CpuFallback(error) => {
            let reason = match error {
                AcceleratorFailure::Unavailable => "unavailable",
                AcceleratorFailure::DeviceLost => "device_lost",
                AcceleratorFailure::ResourceLimit => "resource_limit",
                AcceleratorFailure::Dispatch => "dispatch",
                AcceleratorFailure::Readback => "readback",
                AcceleratorFailure::InvalidOutput => "invalid_output",
            };
            ("cpu_fallback", Some(reason))
        }
        Backend::AcceleratorVerified => ("wgpu_verified", None),
    };
    let adapter = accelerator.adapter_info().map(vector_adapter_report);
    Ok(json!({
        "values": result.values,
        "requested_mode": requested_mode,
        "backend": backend,
        "fallback": fallback,
        "adapter": adapter,
    }))
}

// Input artifacts must not be replaced by a command's output. A project
// explicitly edited in place remains allowed.
fn protect_input(input: &Path, destination: &Path, message: &str) -> Result<(), CliError> {
    if input == destination
        || matches!((fs::canonicalize(input), fs::canonicalize(destination)),
            (Ok(source), Ok(target)) if source == target)
    {
        return Err(problem("invalid_destination", message));
    }
    Ok(())
}

fn protect_request(request: &Path, destination: &Path) -> Result<(), CliError> {
    protect_input(
        request,
        destination,
        "Project output must differ from the input request.",
    )
}

fn checked_evaluate(project: &Project, budget: Option<Duration>) -> Result<Evaluation, CliError> {
    let start = Instant::now();
    let expired = || budget.is_some_and(|limit| start.elapsed() >= limit);
    let result = graph_api::evaluate(&project.graph, &expired)
        .map_err(|message| problem("invalid_graph", message))?;
    let timed_out = expired();
    let mut errors = Vec::new();
    for node in &project.graph.nodes {
        let message = match result.outputs.get(&node.id) {
            Some(Ok(_)) => continue,
            Some(Err(message)) => message.as_str(),
            None => "No evaluation result was produced for this node.",
        };
        errors.push(json!({
            "node_id": node.id,
            "kind": node.kind,
            "message": message.chars().take(MAX_ERROR_CHARS).collect::<String>()
        }));
    }
    if timed_out || result.cancelled || !errors.is_empty() {
        return Err(CliError {
            code: if timed_out {
                "evaluation_timeout"
            } else if result.cancelled {
                "evaluation_cancelled"
            } else {
                "evaluation_failed"
            },
            message: if timed_out {
                "Graph evaluation exceeded its time budget.".into()
            } else {
                format!(
                    "Evaluation did not complete successfully; {} node error(s).",
                    errors.len()
                )
            },
            nodes: errors,
            diagnostics: Some(Box::new(diagnostics::diagnose(&project.graph, &result))),
            port_evaluation: None,
        });
    }
    Ok(result)
}

fn value_kind(value: &Value) -> &'static str {
    match value {
        Value::Number(_) => "number",
        Value::Point(_) => "point",
        Value::Curve(_) => "curve",
        Value::Mesh(_) => "mesh",
        Value::Surface(_) => "surface",
        Value::Solid(_) => "solid",
        Value::Brep(_) => "brep",
        Value::Cage(_) => "cage",
        Value::Gcode(_) => "gcode",
        Value::Plane(_) => "plane",
        Value::Path(_) => "path",
        Value::Null => "null",
        Value::Text(_) => "text",
    }
}

fn preview(value: &Value) -> Json {
    match value {
        Value::Number(number) => json!({"kind": "number", "value": number}),
        Value::Point(point) => json!({"kind": "point", "value": point}),
        Value::Curve(curve) => json!({
            "kind": "curve", "display_points": curve.points.len(), "closed": curve.closed,
            "has_curve_geometry": curve.geometry.is_some()
        }),
        Value::Mesh(mesh) => json!({
            "kind": "mesh", "vertex_count": mesh.vertices.len(), "triangle_count": mesh.triangles.len()
        }),
        Value::Surface(_) => json!({"kind": "surface"}),
        Value::Solid(_) => json!({"kind": "solid"}),
        Value::Brep(b) => json!({
            "kind": "brep", "faces": b.face_count(), "closed": b.is_closed(),
            "triangle_count": b.preview().triangles.len()
        }),
        Value::Cage(c) => json!({
            "kind": "cage", "control_points": c.vertices().len(), "faces": c.faces().len()
        }),
        Value::Gcode(job) => json!({
            "kind": "gcode", "path_count": job.paths.len(), "layers": job.layer_count()
        }),
        Value::Plane(p) => json!({
            "kind": "plane", "origin": p.origin, "x_axis": p.x_axis, "y_axis": p.y_axis
        }),
        Value::Path(path) => json!({"kind": "path", "indices": path}),
        Value::Null => json!({"kind": "null"}),
        Value::Text(text) => json!({"kind": "text", "chars": text.chars().count()}),
    }
}

fn tree_summary(tree: &Tree) -> Json {
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    for value in tree.branches.values().flatten() {
        *kinds.entry(value_kind(value)).or_default() += 1;
    }
    let items = tree.item_count();
    let preview: Vec<_> = tree
        .branches
        .values()
        .flatten()
        .take(PREVIEW_ITEMS)
        .map(preview)
        .collect();
    json!({
        "branch_count": tree.branches.len(),
        "empty_branches": tree.branches.values().filter(|items| items.is_empty()).count(),
        "item_count": items,
        "kinds": kinds,
        "preview": preview,
        "preview_truncated": items > PREVIEW_ITEMS
    })
}

fn project_summary(project: &Project) -> Json {
    json!({
        "name": project.name,
        "schema_version": project.schema_version,
        "node_count": project.graph.nodes.len()
    })
}

fn evaluation_summary(project: &Project, evaluation: &Evaluation) -> Json {
    let nodes: Vec<_> = project
        .graph
        .nodes
        .iter()
        .map(|node| {
            let mut result = json!({
                "node_id": node.id, "kind": node.kind, "disabled": node.off,
                "elapsed_ms": evaluation.node_timings.get(&node.id).map(|timing| timing.elapsed_ms)
            });
            if let Some(Ok(tree)) = evaluation.outputs.get(&node.id) {
                result["data"] = tree_summary(tree);
            }
            result
        })
        .collect();
    json!({
        "computed": evaluation.computed, "cached": evaluation.cached,
        "elapsed_ms": evaluation.elapsed_ms, "cancelled": evaluation.cancelled,
        "preview_limit_per_node": PREVIEW_ITEMS, "nodes": nodes
    })
}

fn save_evaluated(
    project: &Project,
    destination: &Path,
    budget: Option<Duration>,
) -> Result<Json, CliError> {
    let evaluation = checked_evaluate(project, budget)?;
    persistence::save(destination, project).map_err(|message| problem("save_failed", message))?;
    Ok(json!({
        "destination": destination.to_string_lossy(),
        "project": project_summary(project),
        "evaluation": evaluation_summary(project, &evaluation)
    }))
}

// Shared selection rules for export and read-only manufacturing inspection.
fn mesh_outputs(
    project_path: &Path,
    budget: Option<Duration>,
) -> Result<(Project, Vec<Tree>, Vec<u64>), CliError> {
    let project = load_project(project_path)?;
    let mut evaluation = checked_evaluate(&project, budget)?;
    let outputs: Vec<_> = project
        .graph
        .nodes
        .iter()
        .filter(|node| node.kind == NodeKind::Output)
        .collect();
    if outputs.is_empty() {
        return Err(problem(
            "output_required",
            "Connect the intended mesh to an explicit Output node.",
        ));
    }
    let mut trees = Vec::with_capacity(outputs.len());
    let mut output_ids = Vec::with_capacity(outputs.len());
    for node in outputs {
        if node.off {
            return Err(node_problem(
                "disabled_output",
                node.id,
                "An Output node is disabled.",
            ));
        }
        let tree = evaluation
            .outputs
            .remove(&node.id)
            .ok_or_else(|| {
                node_problem(
                    "missing_output",
                    node.id,
                    "The Output node has no evaluation result.",
                )
            })?
            .map_err(|message| node_problem("evaluation_failed", node.id, &message))?;
        if tree.item_count() == 0 {
            return Err(node_problem(
                "empty_output",
                node.id,
                "The Output node contains no mesh values.",
            ));
        }
        for value in tree.branches.values().flatten() {
            match value {
                Value::Mesh(mesh) if !mesh.vertices.is_empty() && !mesh.triangles.is_empty() => {}
                Value::Mesh(_) => {
                    return Err(node_problem(
                        "empty_mesh",
                        node.id,
                        "The Output node contains an empty mesh.",
                    ));
                }
                _ => {
                    return Err(node_problem(
                        "unsupported_output",
                        node.id,
                        &format!(
                            "Output contains {} data. Explicit mesh conversion is required for STL.",
                            value_kind(value)
                        ),
                    ));
                }
            }
        }
        output_ids.push(node.id);
        trees.push(tree);
    }
    Ok((project, trees, output_ids))
}

fn manufacturing_check(project_path: &Path, budget: Option<Duration>) -> Result<Json, CliError> {
    let start = Instant::now();
    let (project, trees, output_ids) = mesh_outputs(project_path, budget)?;
    let stop = || budget.is_some_and(|limit| start.elapsed() >= limit);
    let meshes: Vec<_> = trees
        .iter()
        .flat_map(|tree| tree.branches.values().flatten())
        .filter_map(|value| match value {
            Value::Mesh(mesh) => Some(mesh.as_ref()),
            _ => None,
        })
        .take(17)
        .collect();
    let report = nodes::manufacturing_report::inspect(
        &meshes,
        nodes::manufacturing_report::Settings::default(),
        &stop,
    )
    .map_err(|message| problem("manufacturing_check_failed", message))?;
    Ok(json!({
        "project": project_summary(&project),
        "output_node_ids": output_ids,
        "report": report,
        "text": report.to_text()
    }))
}

fn export_stl(
    project_path: &Path,
    destination: &Path,
    budget: Option<Duration>,
) -> Result<Json, CliError> {
    if project_path == destination
        || matches!((fs::canonicalize(project_path), fs::canonicalize(destination)),
            (Ok(source), Ok(target)) if source == target)
    {
        return Err(problem(
            "invalid_destination",
            "STL output must differ from the input project.",
        ));
    }
    // Keep extensionless output for existing automation, but never write
    // binary STL to a filename that explicitly advertises another format.
    if destination
        .extension()
        .is_some_and(|extension| !extension.eq_ignore_ascii_case("stl"))
    {
        return Err(problem(
            "invalid_destination",
            "STL output extension must be .stl if specified.",
        ));
    }
    let (project, trees, output_ids) = mesh_outputs(project_path, budget)?;
    // Every selected value was checked before any write. The shared exporter
    // validates indices, coordinates, degeneracy and f32 STL precision, then
    // uses persistence::atomic_write; no intermediate graph output is exported.
    let report = persistence::export_stl(destination, &trees)
        .map_err(|message| problem("export_failed", message))?;
    Ok(json!({
        "destination": destination.to_string_lossy(),
        "project": project_summary(&project),
        "output_node_ids": output_ids,
        "format": "binary_stl",
        "units": "millimeters",
        "mesh_count": report.mesh_count,
        "vertices": report.vertices,
        "triangles": report.triangles,
        "bounds": report.bounds,
        "signed_volume_mm3": report.signed_volume_mm3,
        "open_edges": report.open_edges,
        "non_manifold_edges": report.non_manifold_edges,
        "non_manifold_vertices": report.non_manifold_vertices,
        "inconsistent_edges": report.inconsistent_edges,
        "duplicate_faces": report.duplicate_faces,
        "degenerate_triangles": report.degenerate_triangles,
        "skipped_values": report.skipped_values,
        "topologically_closed": report.is_closed(),
        "printability_verified": false
    }))
}

fn table_command(command: &str, arguments: &[OsString]) -> Result<Json, CliError> {
    use nodes::tabular::{self, Format};
    let input = Path::new(&arguments[0]);
    let output = Path::new(&arguments[arguments.len() - 1]);
    protect_input(input, output, "Table output must differ from its input.")?;
    let fail = |message: String| problem("table_exchange", message);
    match command {
        "table-convert" => {
            let workbook = Format::for_path(input)
                .and_then(|format| format.decode(&tabular::read_file(input)?))
                .map_err(fail)?;
            let bytes = Format::for_path(output)
                .and_then(|format| format.encode(&workbook))
                .map_err(fail)?;
            persistence::save_bytes_atomic(output, &bytes).map_err(fail)?;
            Ok(json!({"sheets": workbook.sheets.len(), "bytes": bytes.len()}))
        }
        "table-import" | "table-import-skip-text" | "tree-import" => {
            if !output
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("morph"))
            {
                return Err(problem("invalid_destination", "Expected .morph output."));
            }
            let bytes = tabular::read_file(input).map_err(fail)?;
            let mut graph = nodes::model::Graph::default();
            let (id, missing, skipped) = if command == "tree-import" {
                let tree = tabular::decode_tree_json(&bytes).map_err(fail)?;
                let id = graph.add(NodeKind::Number, [0., 0.]).map_err(fail)?;
                graph.bake_node(id, &tree).map_err(fail)?;
                (id, 0, Vec::new())
            } else {
                let workbook = Format::for_path(input)
                    .and_then(|format| format.decode(&bytes))
                    .map_err(fail)?;
                let (id, projected) = workbook
                    .import_fixed(&mut graph, [0., 0.], command == "table-import-skip-text")
                    .map_err(fail)?;
                (id, projected.missing, projected.skipped)
            };
            let project = Project::new("Table snapshot", graph);
            persistence::save(output, &project).map_err(fail)?;
            Ok(json!({
                "node_id": id, "missing": missing, "skipped_paths": skipped,
                "fixed_snapshot": true
            }))
        }
        "table-export" | "tree-export" => {
            let id = arguments[1]
                .to_str()
                .and_then(|s| s.parse::<u64>().ok())
                .ok_or_else(|| problem("usage", "Expected numeric node ID."))?;
            let project = load_project(input)?;
            let evaluation = checked_evaluate(&project, None)?;
            let tree = evaluation
                .outputs
                .get(&id)
                .ok_or_else(|| problem("table_exchange", "Node not found."))?
                .as_ref()
                .map_err(|message| problem("table_exchange", message))?;
            let bytes = if command == "tree-export" {
                if Format::for_path(output).map_err(fail)? != Format::Json {
                    return Err(problem("invalid_destination", "Expected .json output."));
                }
                tabular::encode_tree_json(tree).map_err(fail)?
            } else {
                let book = tabular::workbook_from_tree(tree).map_err(fail)?;
                Format::for_path(output)
                    .and_then(|format| format.encode(&book))
                    .map_err(fail)?
            };
            persistence::save_bytes_atomic(output, &bytes).map_err(fail)?;
            Ok(json!({"node_id": id, "bytes": bytes.len()}))
        }
        _ => Err(problem("usage", "Unknown table command.")),
    }
}

fn cad_command(
    input: &Path,
    request: &Path,
    destination: Option<&Path>,
    budget: Option<Duration>,
) -> Result<Json, CliError> {
    if let Some(destination) = destination {
        protect_request(request, destination)?;
        protect_input(
            input,
            destination,
            "CAD output must differ from the source project.",
        )?;
        if !destination
            .extension()
            .and_then(OsStr::to_str)
            .is_some_and(|ext| ext.eq_ignore_ascii_case("morph"))
        {
            return Err(problem("invalid_destination", "CAD output must be .morph."));
        }
    }
    let mut project = load_project(input)?;
    let bytes = read_request_bytes(request)?;
    let invocation: Invocation = if request
        .extension()
        .and_then(OsStr::to_str)
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cadcmd"))
    {
        let text = std::str::from_utf8(&bytes)
            .map_err(|error| problem("invalid_request", error.to_string()))?;
        Invocation::from_named_text(text).map_err(|error| problem("invalid_request", error))?
    } else {
        serde_json::from_slice(&bytes)
            .map_err(|error| problem("invalid_request", error.to_string()))?
    };
    let start = Instant::now();
    let expired = || budget.is_some_and(|limit| start.elapsed() >= limit);
    let mut runner = invocation
        .prepare(&project.graph, 0, [0., 0.], &expired)
        .map_err(|message| {
            if expired() {
                problem("evaluation_timeout", message)
            } else {
                problem("cad_command_failed", message)
            }
        })?;
    let kind = runner
        .kind()
        .ok_or_else(|| problem("cad_command_failed", "Missing command."))?;
    let preview = tree_summary(
        runner
            .preview()
            .ok_or_else(|| problem("cad_command_failed", "Missing preview."))?,
    );
    if expired() {
        return Err(problem("evaluation_timeout", "CAD command timed out."));
    }
    let Some(destination) = destination else {
        runner.cancel();
        return Ok(json!({"command_id": kind.id(), "confirmed": false, "preview": preview}));
    };
    let id = runner
        .confirm(&mut project.graph, 0)
        .map_err(|message| problem("cad_command_failed", message))?;
    let remaining = budget.map(|limit| limit.saturating_sub(start.elapsed()));
    let mut result = save_evaluated(&project, destination, remaining)?;
    result["command_id"] = json!(kind.id());
    result["output_node_id"] = json!(id);
    result["confirmed"] = json!(true);
    result["preview"] = preview;
    Ok(result)
}

fn collaboration_command(command: &str, arguments: &[OsString]) -> Result<Json, CliError> {
    use nodes::collaboration::{self, Resolutions};
    let load = |index: usize| {
        persistence::load(Path::new(&arguments[index]))
            .map_err(|message| problem("invalid_project", message))
    };
    let (base, ours, theirs) = (load(0)?, load(1)?, load(2)?);
    let resolutions = if command == "collab-merge" {
        let bytes = read_request_bytes(Path::new(&arguments[3]))?;
        Some(
            serde_json::from_slice::<Resolutions>(&bytes)
                .map_err(|error| problem("invalid_resolution", error.to_string()))?,
        )
    } else {
        None
    };
    let prepared = collaboration::prepare(&base, &ours, &theirs, resolutions.as_ref(), &|| false)
        .map_err(|message| problem("collaboration_failed", message))?;
    if command == "collab-review" || !prepared.review.applicable {
        return Ok(json!({"review": prepared.review, "saved": false}));
    }
    // Reread all snapshots before publication. Do not replace any input,
    // existing directory, symlink or previous merge output.
    for (index, expected) in [&base, &ours, &theirs].into_iter().enumerate() {
        let current = load(index)?;
        let exact = |project: &Project| {
            persistence::encode_normal_copy(project)
                .map_err(|message| problem("collaboration_failed", message))
        };
        if exact(expected)? != exact(&current)? {
            return Err(problem("stale_revision", "Input changed; review again."));
        }
    }
    let candidate = prepared
        .candidate()
        .ok_or_else(|| problem("collaboration_failed", "No validated candidate."))?;
    let directory = Path::new(&arguments[4]);
    fs::create_dir(directory).map_err(|error| problem("new_directory", error.to_string()))?;
    if let Err(message) = persistence::save(&directory.join("merged.morph"), candidate) {
        let _ = fs::remove_dir(directory);
        return Err(problem("save_failed", message));
    }
    Ok(json!({"review": prepared.review, "saved": true}))
}

fn step_bore_volume_range(path: &Path) -> Result<Json, CliError> {
    const MAX_PILOT_BYTES: u64 = 4 * 1024 * 1024;
    let metadata = fs::metadata(path).map_err(|e| problem("read_failed", e.to_string()))?;
    if !metadata.is_file() || metadata.len() > MAX_PILOT_BYTES {
        return Err(problem(
            "unsupported_input",
            "Expected a regular STEP file at most 4 MiB.",
        ));
    }
    let file = File::open(path).map_err(|e| problem("read_failed", e.to_string()))?;
    if !file
        .metadata()
        .map_err(|e| problem("read_failed", e.to_string()))?
        .is_file()
    {
        return Err(problem(
            "unsupported_input",
            "Expected a regular STEP file.",
        ));
    }
    let mut bytes = Vec::new();
    file.take(MAX_PILOT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| problem("read_failed", e.to_string()))?;
    if bytes.len() as u64 > MAX_PILOT_BYTES {
        return Err(problem(
            "unsupported_input",
            "STEP file exceeds the 4 MiB pilot limit.",
        ));
    }
    let text =
        std::str::from_utf8(&bytes).map_err(|_| problem("invalid_step", "Expected STEP text."))?;
    let import =
        solidcraft_kernel::step_import(text).map_err(|e| problem("invalid_step", e.to_string()))?;
    let unsupported =
        || json!({"status":"not_certified","unit":"mm3","lower_mm3":null,"upper_mm3":null});
    if !import.warnings.is_empty() {
        return Ok(unsupported());
    }
    let [body] = import.bodies.as_slice() else {
        return Ok(unsupported());
    };
    if !body.closed {
        return Ok(unsupported());
    }
    Ok(
        match solidcraft_kernel::certified_xy_round_bore_volume_bounds_mm3(&body.body) {
            Some([lo, hi]) => {
                json!({"status":"certified","unit":"mm3","lower_mm3":lo,"upper_mm3":hi})
            }
            None => unsupported(),
        },
    )
}

fn run(command: &str, arguments: &[OsString]) -> Result<Json, CliError> {
    if command == "files" {
        return ai_files::run(arguments);
    }
    let expected = match command {
        "catalog" | "capabilities" | "version" | "--version" => 0,
        "validate"
        | "evaluate"
        | "diagnose"
        | "inspect-package"
        | "port-inspect"
        | "port-evaluate"
        | "manufacturing-check"
        | "step-bore-volume-range" => 1,
        "build" | "export-stl" | "diff" | "diff-content" | "inspect-ghx" | "convert-ghx"
        | "unpack-part" | "vector-add" | "recognize-scan" | "site-analysis" | "port-migrate"
        | "cad-preview" | "port-evaluate-v3" => 2,
        "migration-ghx" => 2,
        "table-convert" | "table-import" | "table-import-skip-text" | "tree-import" => 2,
        "apply" | "pack-part" | "capability-apply" | "port-edit" | "cad" | "cad-apply"
        | "collab-review" => 3,
        "table-export" | "tree-export" => 3,
        "collab-merge" => 5,
        _ => return Err(problem("usage", "Unknown command. Run nodes-cli --help.")),
    };
    let supports_budget = matches!(
        command,
        "evaluate"
            | "diagnose"
            | "build"
            | "apply"
            | "export-stl"
            | "convert-ghx"
            | "capability-apply"
            | "cad"
            | "recognize-scan"
            | "site-analysis"
            | "port-evaluate"
            | "port-evaluate-v3"
            | "manufacturing-check"
            | "cad-preview"
            | "cad-apply"
    );
    let (arguments, budget) = if supports_budget && arguments.len() == expected + 2 {
        if arguments[expected].to_str() != Some("--timeout-ms") {
            return Err(problem("usage", "Expected --timeout-ms MILLISECONDS."));
        }
        let milliseconds = arguments[expected + 1]
            .to_str()
            .filter(|value| !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|value| value.parse::<u64>().ok())
            .ok_or_else(|| {
                problem(
                    "usage",
                    "Timeout must be an unsigned integer in milliseconds.",
                )
            })?;
        (
            &arguments[..expected],
            Some(Duration::from_millis(milliseconds)),
        )
    } else {
        (arguments, None)
    };
    if arguments.len() != expected {
        return Err(problem(
            "usage",
            "Incorrect argument count. Run nodes-cli --help.",
        ));
    }
    match command {
        "version" | "--version" => Ok(json!({
            "app_version": env!("CARGO_PKG_VERSION"),
            "release_channel": null
        })),
        "table-convert"
        | "table-import"
        | "table-import-skip-text"
        | "tree-import"
        | "table-export"
        | "tree-export" => table_command(command, arguments),
        "catalog" => Ok(json!({"catalog": graph_api::catalog()})),
        "capabilities" => Ok(json!({"catalog": capabilities::catalog()})),
        "step-bore-volume-range" => step_bore_volume_range(Path::new(&arguments[0])),
        "port-inspect" => ports::inspect(Path::new(&arguments[0])),
        "port-evaluate" => ports::evaluate(Path::new(&arguments[0]), budget),
        "port-evaluate-v3" => ports::evaluate_v3(Path::new(&arguments[0]), &arguments[1], budget),
        "port-migrate" => ports::migrate(Path::new(&arguments[0]), Path::new(&arguments[1])),
        "capability-apply" => {
            let destination = Path::new(&arguments[2]);
            protect_request(Path::new(&arguments[1]), destination)?;
            let mut project = load_project(Path::new(&arguments[0]))?;
            let bytes = read_request_bytes(Path::new(&arguments[1]))?;
            let request = capabilities::parse_graph_request(&bytes)
                .map_err(|message| problem("invalid_request", message))?;
            let aliases = capabilities::apply_graph(&mut project.graph, &request)
                .map_err(|message| problem("apply_failed", message))?;
            let mut result = save_evaluated(&project, destination, budget)?;
            let ids: BTreeMap<_, _> = aliases
                .into_iter()
                .map(|(alias, id)| (alias, id.to_string()))
                .collect();
            result["node_ids"] = json!(ids);
            Ok(result)
        }
        "port-edit" => {
            let source = Path::new(&arguments[0]);
            let destination = Path::new(&arguments[2]);
            protect_input(
                source,
                destination,
                "Tagged port edit requires a separate output.",
            )?;
            protect_request(Path::new(&arguments[1]), destination)?;
            let bytes = read_request_bytes(Path::new(&arguments[1]))?;
            let request = capabilities::parse_port_request(&bytes)
                .map_err(|message| problem("invalid_request", message))?;
            let mut project = nodes::multi_port::PortProject::load_tagged(source)
                .map_err(|message| problem("invalid_project", message))?;
            capabilities::apply_port_wires(&mut project, &request)
                .map_err(|message| problem("apply_failed", message))?;
            let encoded = project
                .encode()
                .map_err(|message| problem("invalid_project", message))?;
            persistence::save_bytes_atomic(destination, &encoded)
                .map_err(|message| problem("save_failed", message))?;
            Ok(json!({
                "destination": destination.to_string_lossy(),
                "port_schema_version": nodes::multi_port::PORT_SCHEMA_VERSION,
                "wire_count": project.wires.len(),
                "evaluation_performed": false
            }))
        }
        "cad" => {
            let destination = Path::new(&arguments[2]);
            protect_request(Path::new(&arguments[1]), destination)?;
            let bytes = read_request_bytes(Path::new(&arguments[1]))?;
            let request = capabilities::parse_cad_request(&bytes)
                .map_err(|message| problem("invalid_request", message))?;
            match request.command {
                capabilities::CadCommand::ExportStl => {
                    export_stl(Path::new(&arguments[0]), destination, budget)
                }
            }
        }
        "cad-preview" | "cad-apply" => cad_command(
            Path::new(&arguments[0]),
            Path::new(&arguments[1]),
            arguments.get(2).map(Path::new),
            budget,
        ),
        "validate" => {
            let project = load_project(Path::new(&arguments[0]))?;
            Ok(json!({"project": project_summary(&project), "evaluation_performed": false}))
        }
        "evaluate" => {
            let project = load_project(Path::new(&arguments[0]))?;
            let evaluation = checked_evaluate(&project, budget)?;
            Ok(
                json!({"project": project_summary(&project), "evaluation": evaluation_summary(&project, &evaluation)}),
            )
        }
        "diagnose" => {
            let project = load_project(Path::new(&arguments[0]))?;
            let evaluation = checked_evaluate(&project, budget)?;
            Ok(json!({
                "project": project_summary(&project),
                "diagnostics": diagnostics::diagnose(&project.graph, &evaluation)
            }))
        }
        "diff" | "diff-content" => {
            let before = persistence::load(Path::new(&arguments[0]))
                .map_err(|message| problem("invalid_project", message))?;
            let after = persistence::load(Path::new(&arguments[1]))
                .map_err(|message| problem("invalid_project", message))?;
            let report = nodes::project_diff::compare(&before, &after, command == "diff-content")
                .map_err(|message| problem("diff_failed", message))?;
            Ok(json!(report))
        }
        "collab-review" | "collab-merge" => collaboration_command(command, arguments),
        "build" => {
            protect_request(Path::new(&arguments[0]), Path::new(&arguments[1]))?;
            let request = read_request(Path::new(&arguments[0]))?;
            let project =
                graph_api::build(&request).map_err(|message| problem("build_failed", message))?;
            save_evaluated(&project, Path::new(&arguments[1]), budget)
        }
        "apply" => {
            protect_request(Path::new(&arguments[1]), Path::new(&arguments[2]))?;
            let mut project = load_project(Path::new(&arguments[0]))?;
            let request = read_request(Path::new(&arguments[1]))?;
            let aliases = graph_api::apply(&mut project.graph, &request)
                .map_err(|message| problem("apply_failed", message))?;
            let mut result = save_evaluated(&project, Path::new(&arguments[2]), budget)?;
            result["node_ids"] = json!(aliases);
            Ok(result)
        }
        "inspect-ghx" => {
            let input = Path::new(&arguments[0]);
            let destination = Path::new(&arguments[1]);
            ghx::inspect_file(input, destination)
                .map_err(|message| problem("ghx_inspection_failed", message))?;
            Ok(json!({
                "destination": destination.to_string_lossy(),
                "evaluation_performed": false
            }))
        }
        "migration-ghx" => {
            let input = Path::new(&arguments[0]);
            let destination = Path::new(&arguments[1]);
            nodes::ghx_migration::write_report(input, destination)
                .map_err(|message| problem("ghx_migration_failed", message))?;
            Ok(json!({
                "destination": destination.to_string_lossy(),
                "evaluation_performed": false
            }))
        }
        "convert-ghx" => {
            let input = Path::new(&arguments[0]);
            let destination = Path::new(&arguments[1]);
            if !destination
                .extension()
                .and_then(|v| v.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("morph"))
            {
                return Err(problem(
                    "invalid_destination",
                    "GHX conversion output must be .morph.",
                ));
            }
            let project = ghx::convert_path(input)
                .map_err(|message| problem("ghx_conversion_failed", message))?;
            save_evaluated(&project, destination, budget)
        }
        "pack-part" => {
            let manifest = Path::new(&arguments[0]);
            let part = Path::new(&arguments[1]);
            let destination = Path::new(&arguments[2]);
            protect_input(
                manifest,
                destination,
                "Package output must differ from the input manifest.",
            )?;
            protect_input(
                part,
                destination,
                "Package output must differ from the input part.",
            )?;
            let package = Package::pack_files(manifest, part)
                .map_err(|message| problem("invalid_package", message))?;
            package
                .save(destination)
                .map_err(|message| problem("package_io", message))?;
            Ok(json!({"package": package.info()}))
        }
        "inspect-package" | "unpack-part" => {
            let input = Path::new(&arguments[0]);
            let destination = arguments.get(1).map(Path::new);
            if let Some(destination) = destination {
                protect_input(
                    input,
                    destination,
                    "Part output must differ from the input package.",
                )?;
            }
            let package =
                Package::load(input).map_err(|message| problem("invalid_package", message))?;
            if let Some(destination) = destination {
                package
                    .unpack_part(destination)
                    .map_err(|message| problem("package_io", message))?;
            }
            Ok(json!({"package": package.info()}))
        }
        "recognize-scan" => scan_report::run(Path::new(&arguments[0]), &arguments[1], budget),
        "site-analysis" => {
            let input = Path::new(&arguments[0]);
            let destination = Path::new(&arguments[1]);
            protect_request(input, destination)?;
            let bytes = read_request_bytes(input)?;
            let start = Instant::now();
            let expired = || budget.is_some_and(|limit| start.elapsed() >= limit);
            nodes::site_analysis::export_request(&bytes, destination, &expired)
                .map_err(|message| problem("site_analysis_failed", message))
        }
        "vector-add" => vector_add(Path::new(&arguments[0]), &arguments[1]),
        "manufacturing-check" => manufacturing_check(Path::new(&arguments[0]), budget),
        "export-stl" => export_stl(Path::new(&arguments[0]), Path::new(&arguments[1]), budget),
        _ => unreachable!(),
    }
}

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    if arguments.is_empty()
        || (arguments.len() == 1 && matches!(arguments[0].to_str(), Some("--help" | "-h" | "help")))
    {
        if io::stdout().lock().write_all(HELP.as_bytes()).is_err() {
            return ExitCode::FAILURE;
        }
        return ExitCode::SUCCESS;
    }
    let command = arguments[0].to_str().unwrap_or("<invalid-command>");
    if command == "workflow" {
        return workflow::entry(&arguments[1..]);
    }
    let response = if command == "quality" {
        nodes_cli_quality::run(&arguments[1..])
    } else {
        run(command, &arguments[1..])
    };
    let (result, status) = match response {
        Ok(value) if command == "collab-merge" && value["saved"] == json!(false) => (
            json!({
                "cli_version": CLI_VERSION, "api_version": graph_api::API_VERSION,
                "command": command, "ok": false, "error": {
                    "code": "merge_blocked", "message": "Resolve conflicts or validation errors first.",
                    "nodes": []
                }, "result": value
            }),
            ExitCode::FAILURE,
        ),
        Ok(value) => (
            json!({
                "cli_version": CLI_VERSION, "api_version": graph_api::API_VERSION,
                "command": command, "ok": true, "result": value
            }),
            ExitCode::SUCCESS,
        ),
        Err(error) => {
            let status = if error.code == "usage" {
                ExitCode::from(2)
            } else {
                ExitCode::FAILURE
            };
            let mut response = json!({
                "cli_version": CLI_VERSION, "api_version": graph_api::API_VERSION,
                "command": command, "ok": false,
                "error": {"code": error.code, "message": error.message, "nodes": error.nodes}
            });
            if let Some(diagnostics) = error.diagnostics {
                response["error"]["diagnostics"] = json!(diagnostics);
            }
            if let Some(report) = error.port_evaluation {
                response["error"]["port_evaluation"] = *report;
            }
            (response, status)
        }
    };
    let mut stdout = io::stdout().lock();
    if let Err(error) = serde_json::to_writer(&mut stdout, &result)
        .map_err(io::Error::other)
        .and_then(|()| writeln!(stdout))
    {
        eprintln!("Unable to write CLI response: {error}");
        return ExitCode::FAILURE;
    }
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vector_adapter_report_distinguishes_renderer_api_type_and_reported_driver() {
        let mut info = wgpu::AdapterInfo {
            name: "fixture renderer".into(),
            vendor: 0,
            device: 0,
            device_type: wgpu::DeviceType::Cpu,
            driver: String::new(),
            driver_info: "fixture OpenGL 4.5".into(),
            ..wgpu::AdapterInfo::new(wgpu::DeviceType::Cpu, wgpu::Backend::Gl)
        };
        assert_eq!(
            vector_adapter_report(&info),
            json!({
                "name": "fixture renderer",
                "software": true,
                "backend": "gl",
                "device_type": "cpu",
                "driver": null,
                "driver_info": "fixture OpenGL 4.5",
            }),
        );

        info.device_type = wgpu::DeviceType::IntegratedGpu;
        info.driver = "fixture Intel driver".into();
        info.driver_info.clear();
        let report = vector_adapter_report(&info);
        assert_eq!(report["software"], false);
        assert_eq!(report["device_type"], "integrated_gpu");
        assert_eq!(report["driver"], "fixture Intel driver");
        assert!(report["driver_info"].is_null());
    }
}

#[cfg(test)]
mod step_bore_volume_range_tests {
    use super::*;
    use solidcraft_geom::Vec3;

    #[test]
    fn experimental_bore_cli_returns_only_bounds_and_does_not_write() {
        let tmp = std::env::temp_dir().join(format!(
            "nodes-bore-range-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&tmp).unwrap();
        struct Scratch(std::path::PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let tmp = Scratch(tmp);
        let stock =
            solidcraft_kernel::box_solid(Vec3::new(-8., -8., 0.), Vec3::new(8., 8., 10.)).unwrap();
        let bit = solidcraft_kernel::cylinder(Vec3::new(0., 0., -1.), Vec3::Z, 2.5, 12.).unwrap();
        let bore = solidcraft_kernel::boolean(&stock, &bit, solidcraft_kernel::BoolOp::Cut)
            .unwrap()
            .unwrap();
        let bore_file = tmp.0.join("穴あき作品.step");
        let plain_file = tmp.0.join("穴なし.step");
        let broken_file = tmp.0.join("不正.step");
        let bore_text = solidcraft_kernel::step_export(&[&bore], "certified bore test").unwrap();
        let plain = solidcraft_kernel::step_export(&[&stock], "uncut stock").unwrap();
        fs::write(&bore_file, &bore_text).unwrap();
        fs::write(&plain_file, &plain).unwrap();
        fs::write(&broken_file, b"not STEP").unwrap();
        let result = |p: &Path| run("step-bore-volume-range", &[p.as_os_str().to_os_string()]);
        let certified = result(&bore_file).unwrap();
        assert_eq!(certified["status"], "certified");
        assert_eq!(certified["unit"], "mm3");
        let lo = certified["lower_mm3"].as_f64().unwrap();
        let hi = certified["upper_mm3"].as_f64().unwrap();
        let exact = 2560. - 62.5 * std::f64::consts::PI;
        assert!(lo <= exact && exact <= hi && hi - lo <= 0.001);
        let rejected = result(&plain_file).unwrap();
        assert_eq!(rejected["status"], "not_certified");
        assert!(rejected["lower_mm3"].is_null() && rejected["upper_mm3"].is_null());
        assert!(result(&broken_file).is_err());
        assert_eq!(fs::read(&bore_file).unwrap(), bore_text.as_bytes());
        assert_eq!(fs::read(&plain_file).unwrap(), plain.as_bytes());
        assert_eq!(fs::read(&broken_file).unwrap(), b"not STEP");
        assert_eq!(fs::read_dir(&tmp.0).unwrap().count(), 3);
    }
}
