//! Built-in template quality gate. What a new user opens first must load, evaluate
//! with the real engine without errors or safety warnings, show non-empty valid
//! geometry, and come back identical after save → load → evaluate.

use nodes::diagnostics;
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::{gcode_nodes, gcode_verify, persistence, templates};
use std::path::{Path, PathBuf};

/// Templates whose shown result is intentionally not a closed print body:
/// the helix and the Voronoi lines are curves; the Miura sheet is an open surface.
const NOT_PRINT_BODIES: [usize; 3] = [3, 18, 19];

fn evaluate_fresh(graph: &Graph) -> Evaluation {
    // A fresh evaluator: nothing is reused from an earlier template or the first pass.
    Evaluator::default().evaluate(graph, &|| false)
}

fn scratch_path(index: usize) -> PathBuf {
    std::env::temp_dir().join(format!(
        "nodes-template-quality-{}-{index}.morph",
        std::process::id()
    ))
}

#[test]
fn every_template_evaluates_cleanly_shows_valid_geometry_and_survives_save_load() {
    assert!(!templates::TEMPLATES.is_empty());
    let mut problems = Vec::new();
    for (index, spec) in templates::TEMPLATES.iter().enumerate() {
        let tag = format!("{index} {}", spec.name);
        let project = match templates::create_checked(index) {
            Ok(project) => project,
            Err(error) => {
                problems.push(format!("{tag}: does not build: {error}"));
                continue;
            }
        };
        if let Err(error) = project.validate() {
            problems.push(format!("{tag}: invalid project: {error}"));
        }

        let first = evaluate_fresh(&project.graph);
        check_clean(&tag, &project.graph, &first, &mut problems);
        check_outputs(index, &tag, &project.graph, &first, &mut problems);

        // Save → load → evaluate must reproduce the document and every node result.
        let path = scratch_path(index);
        let loaded = persistence::save(&path, &project).and_then(|()| persistence::load(&path));
        let _ = std::fs::remove_file(&path);
        let loaded = match loaded {
            Ok(loaded) => loaded,
            Err(error) => {
                problems.push(format!("{tag}: save/load failed: {error}"));
                continue;
            }
        };
        if loaded != project {
            problems.push(format!(
                "{tag}: the loaded project differs from the saved one"
            ));
        }
        if !persistence::same_parameter_bits(&loaded.graph, &project.graph) {
            problems.push(format!("{tag}: parameter bits changed through save/load"));
        }
        let second = evaluate_fresh(&loaded.graph);
        check_clean(
            &format!("{tag} (reloaded)"),
            &loaded.graph,
            &second,
            &mut problems,
        );
        for node in &project.graph.nodes {
            let (a, b) = (first.outputs.get(&node.id), second.outputs.get(&node.id));
            if a != b {
                problems.push(format!(
                    "{tag}: node {} ({:?}) gives a different result after save/load",
                    node.id, node.kind
                ));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "template problems:\n{}",
        problems.join("\n")
    );
}

/// Examples that deliberately demonstrate one failing node (#1152's scalar
/// compiler divides by zero at node 5), matching example_edit_workflows.rs.
const EXPECTED_EXAMPLE_ERRORS: &[(&str, u64)] = &[("optimization/02-scalar-compiler.morph", 5)];

/// The `.morph` example files shipped in `examples/` (opened from 開く) get the
/// same gate, minus the print-body rule: many are curves, surfaces or fields.
#[test]
fn every_bundled_example_file_evaluates_cleanly_and_survives_save_load() {
    fn visit(directory: &Path, found: &mut Vec<PathBuf>) {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                visit(&path, found);
            } else if path.extension().is_some_and(|e| e == "morph") {
                found.push(path);
            }
        }
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut files = Vec::new();
    visit(&root, &mut files);
    assert!(files.len() >= 90, "found only {} examples", files.len());
    let mut problems = Vec::new();
    for (index, path) in files.iter().enumerate() {
        let tag = path.strip_prefix(&root).unwrap().display().to_string();
        let project = match persistence::load(path) {
            Ok(project) => project,
            Err(error) => {
                problems.push(format!("{tag}: does not load: {error}"));
                continue;
            }
        };
        let first = evaluate_fresh(&project.graph);
        if let Some(&(_, id)) = EXPECTED_EXAMPLE_ERRORS
            .iter()
            .find(|(file, _)| path.ends_with(file))
        {
            // This node demonstrates an error on purpose; every other node
            // must still be clean.
            if !matches!(first.outputs.get(&id), Some(Err(_))) {
                problems.push(format!("{tag}: node {id} should fail"));
            }
            let mut rest = project.graph.clone();
            rest.node_mut(id).unwrap().off = true;
            check_clean(&tag, &rest, &evaluate_fresh(&rest), &mut problems);
        } else {
            check_clean(&tag, &project.graph, &first, &mut problems);
        }
        let shown: Vec<_> = project
            .graph
            .nodes
            .iter()
            .filter(|n| !n.off && (n.kind == NodeKind::Output || n.preview))
            .filter_map(|n| first.outputs.get(&n.id)?.as_ref().ok())
            .collect();
        if shown.is_empty() || shown.iter().all(|tree| tree.item_count() == 0) {
            problems.push(format!("{tag}: shows nothing"));
        }
        for tree in shown {
            check_values(&tag, tree, &mut problems);
        }

        let scratch = scratch_path(1000 + index);
        let loaded =
            persistence::save(&scratch, &project).and_then(|()| persistence::load(&scratch));
        let _ = std::fs::remove_file(&scratch);
        let loaded = match loaded {
            Ok(loaded) => loaded,
            Err(error) => {
                problems.push(format!("{tag}: save/load failed: {error}"));
                continue;
            }
        };
        if loaded != project || !persistence::same_parameter_bits(&loaded.graph, &project.graph) {
            problems.push(format!("{tag}: the reloaded project differs"));
        }
        let second = evaluate_fresh(&loaded.graph);
        for node in &project.graph.nodes {
            if first.outputs.get(&node.id) != second.outputs.get(&node.id) {
                problems.push(format!(
                    "{tag}: node {} ({:?}) gives a different result after save/load",
                    node.id, node.kind
                ));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "example problems:\n{}",
        problems.join("\n")
    );
}

/// Every enabled node evaluated without error, the diagnostics agree, and no
/// G-code job carries a safety note (the diagnostics window's errors/warnings).
fn check_clean(tag: &str, graph: &Graph, evaluation: &Evaluation, problems: &mut Vec<String>) {
    if evaluation.cancelled {
        problems.push(format!("{tag}: evaluation was cancelled"));
    }
    for node in graph.nodes.iter().filter(|n| !n.off) {
        match evaluation.outputs.get(&node.id) {
            None => problems.push(format!(
                "{tag}: node {} ({:?}) was not evaluated",
                node.id, node.kind
            )),
            Some(Err(error)) => problems.push(format!(
                "{tag}: node {} ({:?}) failed: {error}",
                node.id, node.kind
            )),
            Some(Ok(tree)) => {
                for value in tree.branches.values().flatten() {
                    if let Value::Gcode(job) = value {
                        for note in &job.notes {
                            let level = if note.error { "error" } else { "warning" };
                            problems.push(format!(
                                "{tag}: node {} ({:?}) G-code {level}: {}",
                                node.id, node.kind, note.text
                            ));
                        }
                    }
                }
            }
        }
    }
    let report = diagnostics::diagnose(graph, evaluation);
    let summary = &report.summary;
    if report.graph_error.is_some()
        || !summary.complete
        || summary.failed_count != 0
        || summary.unevaluated_count != 0
    {
        problems.push(format!(
            "{tag}: diagnostics not clean: graph_error={:?} {summary:?}",
            report.graph_error
        ));
    }
}

fn check_outputs(
    index: usize,
    tag: &str,
    graph: &Graph,
    evaluation: &Evaluation,
    problems: &mut Vec<String>,
) {
    let outputs: Vec<_> = graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Output && !n.off)
        .collect();
    if outputs.is_empty() {
        problems.push(format!("{tag}: no output node"));
    }
    for output in outputs {
        let Some(Ok(tree)) = evaluation.outputs.get(&output.id) else {
            continue; // Reported by check_clean.
        };
        if tree.item_count() == 0 {
            problems.push(format!("{tag}: output {} is empty", output.id));
            continue;
        }
        check_values(tag, tree, problems);
        if !NOT_PRINT_BODIES.contains(&index) {
            check_print_body(tag, tree, problems);
        }
    }
    if graph.nodes.iter().any(|n| gcode_nodes::is_kind(n.kind)) {
        check_gcode(tag, graph, evaluation, problems);
    }
}

fn finite(point: &[f64; 3]) -> bool {
    point.iter().all(|c| c.is_finite())
}

/// Shown values must be finite and structurally sound (non-empty meshes with
/// in-range indices, curves with at least two points).
fn check_values(tag: &str, tree: &Tree, problems: &mut Vec<String>) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut extend = |p: &[f64; 3]| {
        for axis in 0..3 {
            lo[axis] = lo[axis].min(p[axis]);
            hi[axis] = hi[axis].max(p[axis]);
        }
    };
    for (item, value) in tree.branches.values().flatten().enumerate() {
        let bad = |what: &str| format!("{tag}: item {item} ({:?}) {what}", value.kind());
        match value {
            Value::Number(v) if !v.is_finite() => problems.push(bad("is not finite")),
            // A lone point (an intersection, a picked vertex) is a valid result, so
            // points do not count toward the collapse check; curves and meshes do.
            Value::Point(p) if !finite(p) => problems.push(bad("is not finite")),
            Value::Curve(curve) => {
                if curve.points.len() < 2 {
                    problems.push(bad("has fewer than two points"));
                }
                if !curve.points.iter().all(finite) {
                    problems.push(bad("has non-finite points"));
                }
                curve.points.iter().for_each(&mut extend);
            }
            Value::Mesh(mesh) => check_mesh(&bad, mesh, problems, &mut extend),
            Value::Brep(brep) => check_mesh(&bad, brep.preview(), problems, &mut extend),
            _ => {}
        }
    }
    let spans = (0..3).map(|a| hi[a] - lo[a]).collect::<Vec<_>>();
    if spans.iter().all(|s| s.is_finite()) && spans.iter().all(|s| *s <= 1e-6) {
        problems.push(format!("{tag}: shown geometry collapses to a point"));
    }
}

fn check_mesh(
    bad: &dyn Fn(&str) -> String,
    mesh: &nodes::model::Mesh,
    problems: &mut Vec<String>,
    extend: &mut dyn FnMut(&[f64; 3]),
) {
    if mesh.vertices.is_empty() || mesh.triangles.is_empty() {
        problems.push(bad("is an empty mesh"));
    }
    if !mesh.vertices.iter().all(finite) {
        problems.push(bad("has non-finite vertices"));
    }
    let count = mesh.vertices.len();
    if mesh
        .triangles
        .iter()
        .flatten()
        .any(|&i| i as usize >= count)
    {
        problems.push(bad("has out-of-range triangle indices"));
    }
    mesh.vertices.iter().for_each(extend);
}

/// Print outputs: closed, outward, nothing silently dropped by the STL exporter.
fn check_print_body(tag: &str, tree: &Tree, problems: &mut Vec<String>) {
    match persistence::mesh_stats(std::slice::from_ref(tree)) {
        Err(error) => problems.push(format!("{tag}: no printable mesh: {error}")),
        Ok(report) => {
            if report.skipped_values > 0 {
                problems.push(format!(
                    "{tag}: {} value(s) would not be exported: {report:?}",
                    report.skipped_values
                ));
            }
            if !report.is_closed() || report.signed_volume_mm3 <= 0.0 {
                problems.push(format!("{tag}: output not watertight: {report:?}"));
            }
        }
    }
}

/// The save node's job renders and passes the same independent audit as the
/// G-code save button.
fn check_gcode(tag: &str, graph: &Graph, evaluation: &Evaluation, problems: &mut Vec<String>) {
    let jobs: Vec<_> = graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::GcodeWrite && !n.off)
        .filter_map(|n| evaluation.outputs.get(&n.id)?.as_ref().ok())
        .filter_map(gcode_nodes::first_job)
        .collect();
    if jobs.is_empty() {
        problems.push(format!("{tag}: the G-code save node has no job"));
    }
    for job in &jobs {
        match gcode_verify::render_verified(job, &|| false) {
            Ok((text, _, _)) if text.lines().count() > 10 => {}
            Ok((text, _, _)) => problems.push(format!(
                "{tag}: G-code is nearly empty ({} lines)",
                text.lines().count()
            )),
            Err(error) => problems.push(format!("{tag}: G-code fails verification: {error}")),
        }
    }
}
