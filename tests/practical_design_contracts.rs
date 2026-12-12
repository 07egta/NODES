//! Independent practical-design contracts; no production or CI changes.
//! For per-case memory metrics run each test in its own process (see Japanese guide).
use nodes::{
    engine::{Evaluation, Evaluator},
    model::{DataType, NodeId, Tree, Value},
    persistence::{self, Project},
};
use serde::Deserialize;
use serde_json::{Value as Json, json};
use std::{
    collections::BTreeSet,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Deserialize)]
struct Manifest {
    schema_version: u32,
    base_sha: String,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    id: String,
    file: String,
    source: String,
    nodes: usize,
    terminal: NodeId,
    kind: Kind,
    closed: bool,
    expected_items: Option<usize>,
    edit_node: NodeId,
    parameter: String,
    variant_value: f64,
    original_value: f64,
    oracle: Option<Oracle>,
    limits: String,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Mesh,
    Surface,
}

#[derive(Deserialize)]
struct Oracle {
    extent: Option<(usize, f64)>,
    dimensions: Option<[f64; 3]>,
    volume: Option<(NodeId, f64)>,
    mesh_volume: Option<f64>,
    normal_length: Option<(NodeId, f64)>,
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/practical_design")
}

fn manifest() -> Manifest {
    serde_json::from_str(include_str!("fixtures/practical_design/manifest.json")).unwrap()
}

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let nonce = NEXT.fetch_add(1, Ordering::Relaxed);
        let epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "nodes-practical-{}-{epoch}-{nonce}",
            std::process::id()
        ));
        fs::create_dir(&path).expect("create private test directory");
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn tree(e: &Evaluation, id: NodeId) -> &Tree {
    e.outputs[&id].as_ref().unwrap()
}

fn only(e: &Evaluation, id: NodeId) -> &Value {
    let values = tree(e, id);
    assert_eq!(values.item_count(), 1, "node {id}");
    values.branches.values().flatten().next().unwrap()
}

fn near(actual: f64, expected: f64) {
    // Independent design-dimension/analytic oracle tolerance, not a GH tolerance.
    let tolerance = 1e-6 + 1e-8 * expected.abs();
    assert!(
        actual.is_finite() && (actual - expected).abs() <= tolerance,
        "{actual} vs {expected} (tolerance {tolerance})"
    );
}

fn validate_evaluation(project: &Project, e: &Evaluation, c: &Case, phase: &str) {
    eprintln!(
        "PRACTICAL_PHASE {}",
        json!({
            "case": c.id, "phase": phase, "node_count": project.graph.nodes.len(),
            "computed": e.computed, "cached": e.cached, "elapsed_ms": e.elapsed_ms,
            "cancelled": e.cancelled,
        })
    );
    assert!(!e.cancelled, "{} {phase}", c.id);
    assert!(e.elapsed_ms.is_finite() && e.elapsed_ms >= 0.);
    assert_eq!(e.outputs.len(), project.graph.nodes.len());
    for (id, result) in &e.outputs {
        assert!(result.is_ok(), "{} {phase} node {id}: {result:?}", c.id);
    }
    let output = tree(e, c.terminal);
    assert!(output.item_count() > 0, "{} {phase}: empty output", c.id);
    if let Some(expected) = c.expected_items {
        assert_eq!(output.item_count(), expected, "{} {phase}", c.id);
    }
    let kind = match c.kind {
        Kind::Mesh => DataType::Mesh,
        Kind::Surface => DataType::Surface,
    };
    assert!(
        output.branches.values().flatten().all(|v| v.kind() == kind),
        "{} {phase}: wrong representation",
        c.id
    );
}

fn geometry(e: &Evaluation, c: &Case) -> Json {
    let output = tree(e, c.terminal);
    let Some(oracle) = c.oracle.as_ref() else {
        return match c.kind {
            Kind::Mesh => mesh_geometry(output, c, None),
            Kind::Surface => json!({"representation": "surface", "items": output.item_count()}),
        };
    };
    if let Some((node, expected)) = oracle.volume {
        near(only(e, node).number().unwrap(), expected);
    }
    if let Some((node, expected)) = oracle.normal_length {
        let Value::Curve(line) = only(e, node) else {
            panic!("{}: expected normal line", c.id)
        };
        assert!(!line.closed);
        assert_eq!(line.points.len(), 2);
        let distance = (0..3)
            .map(|i| (line.points[1][i] - line.points[0][i]).powi(2))
            .sum::<f64>()
            .sqrt();
        near(distance, expected);
        return json!({
            "representation": "surface", "items": output.item_count(),
            "normal_length_mm": distance,
        });
    }
    match c.kind {
        Kind::Mesh => mesh_geometry(output, c, Some(oracle)),
        Kind::Surface => json!({"representation": "surface", "items": output.item_count()}),
    }
}

fn mesh_geometry(output: &Tree, c: &Case, oracle: Option<&Oracle>) -> Json {
    let mut bounds = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    let mut raw_triangles = 0;
    for v in output.branches.values().flatten() {
        let Value::Mesh(mesh) = v else {
            panic!("{}: expected mesh", c.id)
        };
        assert!(!mesh.vertices.is_empty() && !mesh.triangles.is_empty());
        assert!(mesh.vertices.iter().flatten().all(|v| v.is_finite()));
        raw_triangles += mesh.triangles.len();
        // Independent check of indices and bounds of actually referenced corners.
        for triangle in &mesh.triangles {
            assert!(
                triangle[0] != triangle[1]
                    && triangle[1] != triangle[2]
                    && triangle[2] != triangle[0],
                "{}: repeated vertex index",
                c.id
            );
            for &index in triangle {
                let p = mesh
                    .vertices
                    .get(index as usize)
                    .expect("valid triangle index");
                for (axis, &coord) in p.iter().enumerate() {
                    bounds[0][axis] = bounds[0][axis].min(coord);
                    bounds[1][axis] = bounds[1][axis].max(coord);
                }
            }
        }
    }
    let report = persistence::mesh_stats(std::slice::from_ref(output)).unwrap();
    let dims: [f64; 3] = std::array::from_fn(|i| bounds[1][i] - bounds[0][i]);
    let result = json!({
        "representation": "mesh", "items": output.item_count(),
        "meshes": report.mesh_count, "vertices": report.vertices,
        "triangles": report.triangles, "dimensions_mm": dims,
        "signed_volume_mm3": report.signed_volume_mm3,
        "open_edges": report.open_edges, "non_manifold_edges": report.non_manifold_edges,
        "non_manifold_vertices": report.non_manifold_vertices,
        "inconsistent_edges": report.inconsistent_edges, "duplicate_faces": report.duplicate_faces,
        "degenerate_triangles": report.degenerate_triangles, "closed_topology": report.is_closed(),
        "closed_required": c.closed, "self_intersection_verified": false,
    });
    // Emit actual diagnostics even when a subsequent geometry assertion fails.
    eprintln!("PRACTICAL_GEOMETRY {} {}", c.id, result);
    assert_eq!(report.skipped_values, 0);
    assert_eq!(report.triangles, raw_triangles);
    assert!(raw_triangles > 0 && report.signed_volume_mm3.is_finite());
    assert!(dims.iter().all(|d| d.is_finite() && *d >= 0.));
    if c.closed {
        assert!(report.is_closed(), "{}: {result}", c.id);
        assert!(report.signed_volume_mm3.abs() > 0.);
    }
    if let Some(oracle) = oracle {
        if let Some((axis, expected)) = oracle.extent {
            near(dims[axis], expected);
        }
        if let Some(expected) = oracle.dimensions {
            for (actual, expected) in dims.into_iter().zip(expected) {
                near(actual, expected);
            }
        }
        if let Some(expected) = oracle.mesh_volume {
            near(report.signed_volume_mm3, expected);
        }
    }
    result
}

// Process high-water mark, not just geometry allocations. Opt in only when
// running one exact test per process. A missing OS metric stays null.
fn peak_resident_bytes() -> Option<u64> {
    if std::env::var("NODES_PRACTICAL_MEASURE_PEAK")
        .ok()
        .as_deref()
        != Some("1")
    {
        return None;
    }
    #[cfg(target_os = "linux")]
    {
        let status = fs::read_to_string("/proc/self/status").ok()?;
        let kib = status
            .lines()
            .find_map(|line| line.strip_prefix("VmHWM:"))?
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()?;
        kib.checked_mul(1024)
    }
    #[cfg(target_os = "windows")]
    {
        let query = format!("(Get-Process -Id {}).PeakWorkingSet64", std::process::id());
        let output = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &query])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        std::str::from_utf8(&output.stdout)
            .ok()?
            .trim()
            .parse()
            .ok()
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        None
    }
}

fn verify(id: &str) {
    let c = manifest().cases.into_iter().find(|c| c.id == id).unwrap();
    let path = root().join(&c.file);
    let project = persistence::load(&path).unwrap_or_else(|e| panic!("{}: {e}", c.file));
    assert_eq!(project.graph.nodes.len(), c.nodes);
    let node = project.graph.node(c.edit_node).unwrap();
    assert!(!node.inputs.contains_key(&c.parameter));
    assert_eq!(node.params[&c.parameter], c.variant_value);
    assert_ne!(c.original_value, c.variant_value);
    assert!(!node.off);
    let input = node
        .kind
        .spec()
        .inputs
        .iter()
        .find(|p| p.key == c.parameter.as_str() && p.default.is_some())
        .expect("declared editable numeric input");
    for value in [c.variant_value, c.original_value] {
        assert!(value.is_finite() && value >= input.min && value <= input.max);
        assert!(!input.integer || value.fract() == 0.);
    }

    let mut evaluator = Evaluator::default();
    let cold = evaluator.evaluate(&project.graph, &|| false);
    validate_evaluation(&project, &cold, &c, "cold");
    let actual = geometry(&cold, &c);
    let warm = evaluator.evaluate(&project.graph, &|| false);
    validate_evaluation(&project, &warm, &c, "warm");
    assert_eq!(warm.computed, 0);
    assert_eq!(warm.outputs, cold.outputs);

    let scratch = Scratch::new();
    let path = scratch.0.join("saved.morph");
    persistence::save(&path, &project).unwrap();
    let bytes = fs::metadata(&path).unwrap().len();
    let mut reopened = persistence::load(&path).unwrap();
    assert_eq!(reopened, project);
    let mut fresh = Evaluator::default();
    let reloaded = fresh.evaluate(&reopened.graph, &|| false);
    validate_evaluation(&reopened, &reloaded, &c, "reloaded");
    assert_eq!(reloaded.cached, 0);
    assert_eq!(reloaded.outputs, cold.outputs);

    // Exercise the editable design parameter after reopening, then restore the
    // exact same output, without depending on any historical output snapshot.
    reopened
        .graph
        .node_mut(c.edit_node)
        .unwrap()
        .params
        .insert(c.parameter.clone(), c.original_value);
    reopened.validate().unwrap();
    let edited = fresh.evaluate(&reopened.graph, &|| false);
    validate_evaluation(&reopened, &edited, &c, "edited");
    assert!(edited.computed > 0);
    assert_ne!(edited.outputs[&c.terminal], reloaded.outputs[&c.terminal]);
    reopened
        .graph
        .node_mut(c.edit_node)
        .unwrap()
        .params
        .insert(c.parameter.clone(), c.variant_value);
    let restored = fresh.evaluate(&reopened.graph, &|| false);
    validate_evaluation(&reopened, &restored, &c, "restored");
    assert_eq!(restored.outputs, cold.outputs);

    // The full process peak includes all retained result snapshots and audit,
    // so compare only runs using the same method/profile/platform.
    eprintln!(
        "PRACTICAL_RESULT {}",
        json!({
            "case": c.id, "status": "passed", "node_count": c.nodes,
            "source": c.source, "save_bytes": bytes, "roundtrip_equal": true,
            "cold_ms": cold.elapsed_ms, "warm_ms": warm.elapsed_ms,
            "reloaded_ms": reloaded.elapsed_ms, "edit_ms": edited.elapsed_ms,
            "restore_ms": restored.elapsed_ms, "geometry": actual,
            "peak_process_resident_bytes": peak_resident_bytes(),
            "memory_method": "process lifetime high-water mark; optional isolated case",
            "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
            "debug_assertions": cfg!(debug_assertions), "limitations": c.limits,
            "rhino_comparison_performed": false,
        })
    );
}

#[test]
fn manifest_covers_all_committed_practical_fixtures() {
    let m = manifest();
    assert_eq!(m.schema_version, 1);
    assert_eq!(m.base_sha.len(), 40);
    let ids: BTreeSet<_> = m.cases.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids.len(), m.cases.len());
    let declared: BTreeSet<_> = m.cases.iter().map(|c| c.file.clone()).collect();
    let found: BTreeSet<_> = fs::read_dir(root())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "morph"))
        .map(|p| p.file_name().unwrap().to_str().unwrap().to_owned())
        .collect();
    assert_eq!(declared.len(), m.cases.len());
    assert_eq!(declared, found);
    let expected: BTreeSet<_> = [
        "curved_panel",
        "facade",
        "furniture",
        "gear",
        "lattice",
        "loft",
        "mechanical",
        "print_ring",
        "sculpture",
        "tpms",
        "voronoi",
    ]
    .into_iter()
    .collect();
    assert_eq!(ids, expected);
}

macro_rules! cases {
    ($($id:ident),+ $(,)?) => {$(
        #[test]
        fn $id() {
            verify(stringify!($id));
        }
    )+};
}

cases!(
    facade,
    voronoi,
    curved_panel,
    loft,
    lattice,
    sculpture,
    furniture,
    mechanical,
    print_ring,
    tpms,
    gear,
);
