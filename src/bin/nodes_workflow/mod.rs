//! Bounded, offline workflow for an external agent. No model provider, codec,
//! optimization algorithm or permission system lives here.
use nodes::cluster;
use nodes::diagnostics;
use nodes::engine::Evaluation;
use nodes::graph_api::{self, Request};
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{self, Project};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs::{self, File, Metadata};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAX_PLAN: usize = 1024 * 1024;
const MAX_NODES: usize = 512;
const MAX_ATTEMPTS: usize = 32;
const MAX_BYTES: u64 = 128 * 1024 * 1024;
const USAGE: &str = "usage: nodes-cli workflow WORKSPACE PLAN.json [--validate|--evaluate-only]";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Publish,
    Validate,
    EvaluateOnly,
}

impl Mode {
    fn parse(args: &[OsString]) -> Option<Self> {
        match args {
            [_, _] => Some(Self::Publish),
            [_, _, flag] if flag == "--validate" => Some(Self::Validate),
            [_, _, flag] if flag == "--evaluate-only" => Some(Self::EvaluateOnly),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    version: u32,
    // None means each candidate starts from an empty project.
    source: Option<String>,
    candidates: Vec<Request>,
    goals: Vec<Goal>,
    save: String,
    exports: Vec<Export>,
    cancel_file: Option<String>,
    limits: Limits,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Limits {
    iterations: usize,
    timeout_ms: u64,
    max_weight: usize,
    max_output_bytes: u64,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Metric {
    WidthMm,
    DepthMm,
    HeightMm,
    SignedVolumeMm3,
    Triangles,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Goal {
    Range { metric: Metric, min: f64, max: f64 },
    ClosedMesh,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Format {
    Stl,
    #[serde(rename = "3mf")]
    ThreeMf,
    Obj,
    Step,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    file: String,
    format: Format,
}

impl Format {
    fn extension(self) -> &'static str {
        match self {
            Self::Stl => "stl",
            Self::ThreeMf => "3mf",
            Self::Obj => "obj",
            Self::Step => "step",
        }
    }
}

#[derive(Serialize)]
struct Report {
    status: &'static str,
    message: String,
    attempts: Vec<Json>,
    artifacts: Vec<Json>,
}

impl Default for Report {
    fn default() -> Self {
        Self {
            status: "failed",
            message: String::new(),
            attempts: Vec::new(),
            artifacts: Vec::new(),
        }
    }
}

fn err(error: io::Error) -> String {
    error.to_string()
}

fn short(message: &str) -> String {
    message.chars().take(2048).collect()
}

// Windows ADS/device aliases and both platforms' separators are rejected even
// when running on Unix. Unicode ordinary filenames remain supported.
fn name_ok(name: &str, extension: Option<&str>) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_uppercase();
    let device = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str())
        || ["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(*prefix).is_some_and(|tail| {
                matches!(
                    tail,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        });
    !name.is_empty()
        && name.len() <= 240
        && !name.starts_with('.')
        && !name.starts_with(' ')
        && !name.ends_with(['.', ' '])
        && !device
        && !name
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
        && extension.is_none_or(|ext| {
            Path::new(name)
                .extension()
                .and_then(|value| value.to_str())
                .is_some_and(|value| value.eq_ignore_ascii_case(ext))
        })
}

fn linked(meta: &Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT includes directory junctions.
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    false
}

fn regular(path: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(err)?;
    if linked(&meta) || !meta.is_file() {
        return Err("input must be a regular, non-link file".into());
    }
    Ok(())
}

fn absent(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(err(error)),
        Ok(_) => Err(format!("destination already exists: {}", path.display())),
    }
}

fn read_plan(path: &Path) -> Result<Plan, String> {
    regular(path)?;
    let file = File::open(path).map_err(err)?;
    let meta = file.metadata().map_err(err)?;
    if !meta.is_file() || meta.len() > MAX_PLAN as u64 {
        return Err("plan must be a regular file no larger than 1 MiB".into());
    }
    let mut bytes = Vec::new();
    file.take((MAX_PLAN + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(err)?;
    if bytes.len() > MAX_PLAN {
        return Err("plan exceeds 1 MiB".into());
    }
    serde_json::from_slice(&bytes).map_err(|error| error.to_string())
}

fn preflight(root: &Path, plan_name: &str, plan: &Plan) -> Result<(), String> {
    let limits = &plan.limits;
    if plan.version != 1
        || plan.candidates.is_empty()
        || plan.candidates.len() > MAX_ATTEMPTS
        || !(1..=MAX_ATTEMPTS).contains(&limits.iterations)
        || !(1..=120_000).contains(&limits.timeout_ms)
        || !(1..=nodes::model::MAX_TOTAL_WEIGHT).contains(&limits.max_weight)
        || !(1..=MAX_BYTES).contains(&limits.max_output_bytes)
        || plan.exports.len() > 4
        || !(1..=16).contains(&plan.goals.len())
    {
        return Err("unsupported workflow version or limits".into());
    }
    for request in &plan.candidates {
        if request.api_version != graph_api::API_VERSION
            || request.edits.len() > graph_api::MAX_EDITS
        {
            return Err("unsupported Graph API version or edit count".into());
        }
    }
    for goal in &plan.goals {
        if let Goal::Range { min, max, .. } = goal
            && (!min.is_finite() || !max.is_finite() || min > max)
        {
            return Err("invalid goal range".into());
        }
    }
    let mut names = BTreeSet::from([plan_name.to_lowercase()]);
    let mut add = |name: &str, ext: Option<&str>| -> Result<(), String> {
        if !name_ok(name, ext) || !names.insert(name.to_lowercase()) {
            return Err(format!("invalid or duplicate workspace filename: {name}"));
        }
        Ok(())
    };
    if let Some(source) = &plan.source {
        add(source, Some("morph"))?;
        regular(&root.join(source))?;
    }
    if let Some(cancel) = &plan.cancel_file {
        add(cancel, None)?;
    }
    add(&plan.save, Some("morph"))?;
    absent(&root.join(&plan.save))?;
    for export in &plan.exports {
        add(&export.file, Some(export.format.extension()))?;
        absent(&root.join(&export.file))?;
    }
    Ok(())
}

fn candidate(
    base: Option<&Project>,
    request: &Request,
) -> Result<(Project, BTreeMap<String, NodeId>), String> {
    let mut project = base
        .cloned()
        .unwrap_or_else(|| Project::new("API graph", Graph::default()));
    let aliases = graph_api::apply(&mut project.graph, request)?;
    project.validate()?;
    if project.graph.nodes.len() > MAX_NODES {
        return Err("workflow node limit exceeded".into());
    }
    Ok((project, aliases))
}

// Graph API includes existing decimal IDs in this mapping. Return an alias
// only for a newly named node; an existing node is addressed by its native ID.
fn plan_alias(aliases: &BTreeMap<String, NodeId>, id: NodeId) -> Option<&str> {
    aliases.iter().find_map(|(alias, node_id)| {
        (*node_id == id && !alias.bytes().all(|byte| byte.is_ascii_digit()))
            .then_some(alias.as_str())
    })
}

fn output_trees(project: &Project, evaluation: &Evaluation) -> Result<Vec<Tree>, String> {
    let mut trees = Vec::new();
    for node in project
        .graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Output)
    {
        if node.off {
            return Err(format!("disabled Output {}", node.id));
        }
        let tree = evaluation
            .outputs
            .get(&node.id)
            .ok_or_else(|| format!("missing Output {}", node.id))?
            .as_ref()
            .map_err(Clone::clone)?;
        if tree.item_count() == 0
            || tree.branches.values().flatten().any(|value| match value {
                Value::Mesh(mesh) => mesh.vertices.is_empty() || mesh.triangles.is_empty(),
                Value::Brep(body) => {
                    body.preview().vertices.is_empty() || body.preview().triangles.is_empty()
                }
                _ => true,
            })
        {
            return Err(format!(
                "Output {} must contain nonempty mesh or B-rep data only",
                node.id
            ));
        }
        trees.push(tree.clone());
    }
    if trees.is_empty() {
        return Err("explicit Output node required".into());
    }
    Ok(trees)
}

#[derive(Serialize)]
struct Metrics {
    dimensions_mm: [f64; 3],
    signed_volume_mm3: f64,
    triangles: usize,
    closed: bool,
    basis: &'static str,
}

fn metrics(trees: &[Tree]) -> Result<Metrics, String> {
    let stats = persistence::mesh_stats(trees)?;
    let [lo, hi] = stats.bounds.ok_or("missing mesh bounds")?;
    let dimensions_mm = std::array::from_fn(|i| hi[i] - lo[i]);
    if dimensions_mm.iter().any(|v| !v.is_finite())
        || !stats.signed_volume_mm3.is_finite()
        || stats.skipped_values != 0
    {
        return Err("invalid or incomplete geometry statistics".into());
    }
    let has_brep = trees
        .iter()
        .flat_map(|t| t.branches.values())
        .flatten()
        .any(|value| matches!(value, Value::Brep(_)));
    Ok(Metrics {
        dimensions_mm,
        signed_volume_mm3: stats.signed_volume_mm3,
        triangles: stats.triangles,
        closed: stats.is_closed(),
        basis: if has_brep {
            "brep_display_mesh_approximation"
        } else {
            "evaluated_mesh"
        },
    })
}

fn assess(goal: &Goal, stats: &Metrics) -> bool {
    match goal {
        Goal::ClosedMesh => stats.closed,
        Goal::Range { metric, min, max } => {
            let actual = match metric {
                Metric::WidthMm => stats.dimensions_mm[0],
                Metric::DepthMm => stats.dimensions_mm[1],
                Metric::HeightMm => stats.dimensions_mm[2],
                Metric::SignedVolumeMm3 => stats.signed_volume_mm3,
                Metric::Triangles => stats.triangles as f64,
            };
            actual >= *min && actual <= *max
        }
    }
}

// Check the existing exporters' geometry-family contract without encoding.
// This is not proof that a particular geometry will encode successfully.
fn export_compatibility(exports: &[Export], trees: &[Tree]) -> Result<(), String> {
    for export in exports {
        let native = matches!(export.format, Format::Step);
        let incompatible = trees
            .iter()
            .flat_map(|tree| tree.branches.values())
            .flatten()
            .any(|value| {
                if native {
                    !matches!(value, Value::Brep(_))
                } else {
                    !matches!(value, Value::Mesh(_))
                }
            });
        if incompatible {
            let expected = if native { "native B-rep" } else { "mesh" };
            return Err(format!(
                "{} export requires only {expected} Output values",
                export.format.extension()
            ));
        }
    }
    Ok(())
}

// A private staging directory on the destination filesystem. Never use a
// check-then-replacing rename on the final filenames.
struct Stage(PathBuf);

impl Stage {
    fn new(root: &Path) -> Result<Self, String> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos();
        for i in 0..32 {
            let path = root.join(format!(
                ".nodes-workflow-{}-{stamp}-{i}",
                std::process::id()
            ));
            #[cfg(unix)]
            let builder = {
                use std::os::unix::fs::DirBuilderExt;
                let mut builder = fs::DirBuilder::new();
                builder.mode(0o700);
                builder
            };
            #[cfg(not(unix))]
            let builder = fs::DirBuilder::new();
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(err(error)),
            }
        }
        Err("could not create unique staging directory".into())
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn export_file(
    format: Format,
    path: &Path,
    trees: &[Tree],
    stop: &dyn Fn() -> bool,
) -> Result<Json, String> {
    let values: Vec<_> = trees
        .iter()
        .flat_map(|t| t.branches.values())
        .flatten()
        .collect();
    if matches!(format, Format::Step) {
        let bodies = values
            .iter()
            .map(|value| match value {
                Value::Brep(body) => Ok(body.as_ref()),
                _ => Err(
                    "STEP requires only native B-rep Output values; no automatic mesh conversion",
                ),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let step = nodes::kernel_bridge::step_export(&bodies, stop)?;
        persistence::save_bytes_atomic(path, step.as_bytes())?;
        return Ok(
            json!({"format": "step_ap242", "geometry": "native_brep", "body_count": bodies.len()}),
        );
    }
    if values.iter().any(|value| !matches!(value, Value::Mesh(_))) {
        return Err("mesh export requires explicit Mesh Output values".into());
    }
    match format {
        Format::Stl => {
            let stats = persistence::export_stl(path, trees)?;
            Ok(
                json!({"format": "binary_stl", "geometry": "mesh_f32", "triangles": stats.triangles,
                "topologically_closed": stats.is_closed()}),
            )
        }
        Format::Obj => {
            let stats = persistence::export_obj(path, trees)?;
            Ok(json!({"format": "obj", "geometry": "mesh_f64", "triangles": stats.triangles}))
        }
        Format::ThreeMf => {
            let (meshes, skipped) = nodes::stl_export::gather_meshes(trees)?;
            if skipped != 0 {
                return Err("3MF export would skip geometry".into());
            }
            let bytes = nodes::stl_export::encode_3mf(&meshes)?;
            persistence::save_bytes_atomic(path, &bytes)?;
            Ok(json!({"format": "3mf", "geometry": "mesh", "experimental": true}))
        }
        Format::Step => unreachable!(),
    }
}

fn check_size(path: &Path, total: &mut u64, max: u64) -> Result<u64, String> {
    regular(path)?;
    let size = fs::metadata(path).map_err(err)?.len();
    *total = total.checked_add(size).ok_or("output size overflow")?;
    if size == 0 || *total > max {
        return Err("output is empty or exceeds aggregate byte limit".into());
    }
    Ok(size)
}

fn save_results(
    root: &Path,
    plan: &Plan,
    project: &Project,
    trees: &[Tree],
    stop: &(dyn Fn() -> bool + Sync),
    report: &mut Report,
) -> Result<(), String> {
    if stop() {
        return Err("workflow stopped before staging".into());
    }
    let stage = Stage::new(root)?;
    let project_path = stage.0.join(&plan.save);
    persistence::save(&project_path, project)?;
    let reloaded = graph_api::load_safe(&project_path)?;
    if reloaded != *project || !persistence::same_parameter_bits(&reloaded.graph, &project.graph) {
        return Err("native project round-trip mismatch".into());
    }
    let mut total = 0;
    let size = check_size(&project_path, &mut total, plan.limits.max_output_bytes)?;
    // A fresh evaluator checks the persisted graph, not merely the decoder.
    // BrepValue equality compares its preview and closure flags, not exact
    // native geometry equivalence; do not advertise STEP round-trip proof.
    let fresh = graph_api::evaluate(&reloaded.graph, stop)?;
    if stop()
        || fresh.cancelled
        || fresh.outputs.len() != reloaded.graph.nodes.len()
        || fresh.outputs.values().any(Result::is_err)
        || evaluation_weight(&fresh) > plan.limits.max_weight
        || output_trees(&reloaded, &fresh)?.as_slice() != trees
    {
        return Err("reloaded project did not reproduce the accepted Output values".into());
    }
    drop(fresh);
    let mut files = vec![(
        &plan.save,
        json!({"file": plan.save, "format": "morph", "bytes": size, "reload_verified": true, "output_re_evaluated": true}),
    )];
    for export in &plan.exports {
        if stop() {
            return Err("workflow stopped before export".into());
        }
        let path = stage.0.join(&export.file);
        if matches!(export.format, Format::Stl) {
            let triangles = persistence::mesh_stats(trees)?.triangles as u64;
            if triangles.saturating_mul(50).saturating_add(84)
                > plan.limits.max_output_bytes.saturating_sub(total)
            {
                return Err("STL exceeds remaining output byte budget".into());
            }
        }
        let mut details = export_file(export.format, &path, trees, stop)?;
        let size = check_size(&path, &mut total, plan.limits.max_output_bytes)?;
        details["file"] = json!(export.file);
        details["bytes"] = json!(size);
        details["units"] = json!("millimeters");
        details["printability_verified"] = json!(false);
        files.push((&export.file, details));
    }
    // Check all destinations again before publishing anything. hard_link itself
    // refuses existing files (including a link created after this check).
    for (name, _) in &files {
        absent(&root.join(name))?;
    }
    for (name, details) in files {
        if stop() {
            return Err("workflow stopped during publication".into());
        }
        fs::hard_link(stage.0.join(name), root.join(name)).map_err(err)?;
        report.artifacts.push(details);
    }
    Ok(())
}

fn evaluation_weight(evaluation: &Evaluation) -> usize {
    evaluation
        .outputs
        .values()
        .filter_map(|r| r.as_ref().ok())
        .fold(0usize, |sum, tree| sum.saturating_add(tree.weight()))
}

fn run(args: &[OsString], mode: Mode, report: &mut Report) -> Result<&'static str, String> {
    report.status = "preflight_failed";
    let root_arg = Path::new(&args[0]);
    let meta = fs::symlink_metadata(root_arg).map_err(err)?;
    if linked(&meta) || !meta.is_dir() {
        return Err("workspace must be an explicitly selected, non-link directory".into());
    }
    let root = root_arg.canonicalize().map_err(err)?;
    let plan_name = args[1].to_str().ok_or("plan filename must be Unicode")?;
    if !name_ok(plan_name, Some("json")) {
        return Err("plan must be a workspace-local .json filename".into());
    }
    let start = Instant::now();
    let plan = read_plan(&root.join(plan_name))?;
    preflight(&root, plan_name, &plan)?;
    let cancel = plan.cancel_file.as_ref().map(|name| root.join(name));
    let stop_reason = || {
        if start.elapsed() >= Duration::from_millis(plan.limits.timeout_ms) {
            Some("deadline_exceeded")
        } else if cancel.as_ref().is_some_and(|path| {
            !matches!(fs::symlink_metadata(path), Err(e) if e.kind() == io::ErrorKind::NotFound)
        }) {
            Some("cancel_requested_or_unreadable")
        } else {
            None
        }
    };
    let stop = || stop_reason().is_some();
    if let Some(reason) = stop_reason() {
        report.message = reason.into();
        return Ok("stopped");
    }
    let base = plan
        .source
        .as_ref()
        .map(|name| graph_api::load_safe(&root.join(name)))
        .transpose()?;
    if base
        .as_ref()
        .is_some_and(|p| p.graph.nodes.len() > MAX_NODES)
    {
        return Err("source exceeds workflow node limit".into());
    }
    report.status = "failed";
    let mut invalid = false;
    let count = if mode == Mode::Validate {
        plan.candidates.len()
    } else {
        plan.limits.iterations
    };
    for (index, request) in plan.candidates.iter().take(count).enumerate() {
        if let Some(reason) = stop_reason() {
            report.message = reason.into();
            return Ok("stopped");
        }
        let (project, aliases) = match candidate(base.as_ref(), request) {
            Ok(pair) => pair,
            Err(message) => {
                invalid = true;
                report.attempts.push(
                    json!({"index": index, "status": "invalid_plan", "message": short(&message)}),
                );
                continue;
            }
        };
        if let Some(reason) = stop_reason() {
            report
                .attempts
                .push(json!({"index": index, "status": "stopped"}));
            report.message = reason.into();
            return Ok("stopped");
        }
        if mode == Mode::Validate {
            report.attempts.push(json!({"index": index, "status": "validated", "node_count": project.graph.nodes.len()}));
            continue;
        }
        let evaluation = match graph_api::evaluate(&project.graph, &stop) {
            Ok(evaluation) => evaluation,
            Err(message) => {
                report.attempts.push(json!({"index": index, "status": "evaluation_failed", "message": short(&message)}));
                continue;
            }
        };
        if stop() || evaluation.cancelled {
            report
                .attempts
                .push(json!({"index": index, "status": "stopped"}));
            report.message = stop_reason().unwrap_or("evaluation_cancelled").into();
            return Ok("stopped");
        }
        let weight = evaluation_weight(&evaluation);
        if weight > plan.limits.max_weight {
            report
                .attempts
                .push(json!({"index": index, "status": "weight_limit", "weight": weight}));
            continue;
        }
        let Some(diagnostic) = diagnostics::diagnose_cancellable(&project.graph, &evaluation, stop)
        else {
            report.message = stop_reason().unwrap_or("diagnostic_cancelled").into();
            return Ok("stopped");
        };
        if !diagnostic.summary.complete
            || diagnostic.summary.failed_count != 0
            || diagnostic.graph_error.is_some()
        {
            // Borrow the graph once: the inner closure previously used `move` while reading
            // `project.graph`, which moved `project` out from under the borrow (E0505/E0507).
            let graph = &project.graph;
            let roots: Vec<_> = diagnostic.root_failures.iter().take(16).map(|failure| {
                let inputs: Vec<_> = graph.node(failure.node.id).into_iter().flat_map(|node| {
                    node.kind.spec().inputs.iter().enumerate().filter_map(|(index, input)| {
                        // Report the same resolved default evaluation would use;
                        // a required input has none, so it is never offered as a
                        // concrete repair value.
                        let default = cluster::input_default(graph, node, index, input)?;
                        if node.inputs.contains_key(input.key) { return None; }
                        Some(json!({"key": input.key, "value": node.params.get(input.key).copied().unwrap_or(default),
                            "min": input.min, "max": input.max, "integer": input.integer}))
                    })
                }).take(32).collect();
                json!({"node_id": failure.node.id.to_string(), "node_kind": failure.node.kind,
                    "alias": plan_alias(&aliases, failure.node.id), "message": short(&failure.message),
                    "repairable_numeric_inputs": inputs})
            }).collect();
            report
                .attempts
                .push(json!({"index": index, "status": "evaluation_failed",
                "summary": diagnostic.summary, "graph_error": diagnostic.graph_error,
                "root_failures": roots, "roots_truncated": diagnostic.root_failures.len() > 16,
                "causality": diagnostic.causality}));
            continue;
        }
        let measured = output_trees(&project, &evaluation)
            .and_then(|trees| metrics(&trees).map(|stats| (trees, stats)));
        let (trees, stats) = match measured {
            Ok(pair) => pair,
            Err(message) => {
                report.attempts.push(json!({"index": index, "status": "invalid_geometry", "message": short(&message)}));
                continue;
            }
        };
        if let Some(reason) = stop_reason() {
            report
                .attempts
                .push(json!({"index": index, "status": "stopped"}));
            report.message = reason.into();
            return Ok("stopped");
        }
        let goals: Vec<_> = plan
            .goals
            .iter()
            .map(|goal| json!({"goal": goal, "met": assess(goal, &stats)}))
            .collect();
        let achieved = plan.goals.iter().all(|goal| assess(goal, &stats));
        if achieved && let Err(message) = export_compatibility(&plan.exports, &trees) {
            report.attempts.push(
                json!({"index": index, "status": "export_incompatible", "message": message,
                "weight": weight, "metrics": stats, "goals": goals, "manufacturing_verified": false}),
            );
            continue;
        }
        if let Some(reason) = stop_reason() {
            report
                .attempts
                .push(json!({"index": index, "status": "stopped"}));
            report.message = reason.into();
            return Ok("stopped");
        }
        report.attempts.push(
            json!({"index": index, "status": if achieved { "goals_met" } else { "goals_unmet" },
            "weight": weight, "metrics": stats, "goals": goals, "manufacturing_verified": false}),
        );
        if achieved {
            if mode == Mode::EvaluateOnly {
                report.message = "evaluation_only_no_artifacts".into();
                return Ok("goals_met");
            }
            // Keep only the accepted output trees while reloading and exporting.
            drop(evaluation);
            if let Err(message) = save_results(&root, &plan, &project, &trees, &stop, report) {
                report.message = short(&message);
                return Ok(if !report.artifacts.is_empty() {
                    "partial"
                } else if stop() {
                    "stopped"
                } else {
                    "save_failed"
                });
            }
            return Ok("achieved");
        }
    }
    Ok(if let Some(reason) = stop_reason() {
        report.message = reason.into();
        "stopped"
    } else if mode == Mode::Validate {
        if invalid {
            report.message = "one_or_more_candidates_invalid".into();
            "preflight_failed"
        } else {
            "validated"
        }
    } else {
        report.message = if plan.limits.iterations < plan.candidates.len() {
            "iteration_limit"
        } else {
            "candidates_exhausted"
        }
        .into();
        "not_achieved"
    })
}

pub(super) fn entry(args: &[OsString]) -> ExitCode {
    let mut report = Report::default();
    if let Some(mode) = Mode::parse(args) {
        match run(args, mode, &mut report) {
            Ok(status) => report.status = status,
            Err(message) => report.message = short(&message),
        }
    } else {
        report.status = "usage";
        report.message = USAGE.into();
    }
    let ok = matches!(report.status, "achieved" | "validated" | "goals_met");
    let mut result = json!({"cli_version": super::CLI_VERSION, "api_version": graph_api::API_VERSION,
        "command": "workflow", "ok": ok, "result": &report});
    if !ok {
        result["error"] = json!({"code": format!("workflow_{}", report.status),
            "message": report.message, "nodes": []});
    }
    let mut stdout = io::stdout().lock();
    if serde_json::to_writer(&mut stdout, &result).is_err() || writeln!(stdout).is_err() {
        return ExitCode::FAILURE;
    }
    if ok {
        ExitCode::SUCCESS
    } else if report.status == "usage" {
        ExitCode::from(2)
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_filename_rules() {
        for name in [
            "../x.morph",
            "x/y.morph",
            "x\\y.morph",
            "C:x.morph",
            "a.morph:stream",
            "NUL.morph",
            "COM¹.morph",
            "x.morph.",
            "x.morph ",
            ".hidden.morph",
        ] {
            assert!(!name_ok(name, Some("morph")), "{name}");
        }
        assert!(name_ok("花器 01.morph", Some("morph")));
        assert!(name_ok("PART.MORPH", Some("morph")));
    }
}
