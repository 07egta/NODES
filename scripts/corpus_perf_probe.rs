//! Opt-in paired release probe. Copied unchanged to both revisions by corpus_perf.py.
//! It deliberately uses existing native project/evaluator/export APIs.
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Mesh, NodeId, Tree, Value};
use nodes::{import, persistence};
use serde::Deserialize;
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

#[derive(Deserialize)]
struct Case {
    id: String,
    edit_node: NodeId,
    parameter: String,
    value: f64,
    terminal: NodeId,
    kind: String,
    stl: bool,
    oracle_node: Option<NodeId>,
    expected_before: Option<f64>,
    expected_after: Option<f64>,
}

fn timed<T>(times: &mut BTreeMap<&'static str, f64>, key: &'static str, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = f();
    times.insert(key, start.elapsed().as_secs_f64() * 1000.0);
    result
}

fn checked<'a>(evaluation: &'a Evaluation, case: &Case, n: usize) -> &'a Tree {
    assert!(!evaluation.cancelled, "evaluation cancelled");
    assert_eq!(evaluation.outputs.len(), n, "missing node outputs");
    for (id, output) in &evaluation.outputs {
        assert!(output.is_ok(), "node {id} failed: {:?}", output.as_ref().err());
    }
    let tree = evaluation.outputs[&case.terminal].as_ref().unwrap();
    assert!(tree.item_count() > 0, "empty terminal result");
    assert!(
        tree.branches.values().flatten().all(|v| format!("{:?}", v.kind()) == case.kind),
        "terminal type changed"
    );
    tree
}

fn oracle(evaluation: &Evaluation, case: &Case, expected: Option<f64>) -> Json {
    match (case.oracle_node, expected) {
        (Some(id), Some(expected)) => {
            let tree = evaluation.outputs[&id].as_ref().unwrap();
            assert_eq!(tree.item_count(), 1);
            let actual = tree.branches.values().flatten().next().unwrap().number().unwrap();
            let tolerance = 1e-8_f64.max(expected.abs() * 1e-8);
            assert!((actual - expected).abs() <= tolerance, "independent oracle failed");
            json!({"actual": actual, "expected": expected, "absolute_error": (actual-expected).abs(),
                   "absolute_tolerance": tolerance})
        }
        (None, None) => Json::Null,
        _ => panic!("incomplete analytic oracle"),
    }
}

fn hash_word(hash: &mut u64, word: u64) {
    for byte in word.to_le_bytes() {
        *hash = (*hash ^ u64::from(byte)).wrapping_mul(1099511628211);
    }
}

fn points_summary(points: &[[f64; 3]], hash: &mut u64) -> Json {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in points {
        for i in 0..3 {
            assert!(p[i].is_finite(), "non-finite coordinate");
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
            hash_word(hash, p[i].to_bits());
        }
    }
    if points.is_empty() { Json::Null } else { json!([lo, hi]) }
}

fn mesh_summary(mesh: &Mesh) -> Json {
    let mut hash = 14695981039346656037;
    let bounds = points_summary(&mesh.vertices, &mut hash);
    for t in &mesh.triangles {
        for index in t {
            assert!((*index as usize) < mesh.vertices.len(), "invalid triangle index");
            hash_word(&mut hash, u64::from(*index));
        }
    }
    json!({"vertices": mesh.vertices.len(), "triangles": mesh.triangles.len(),
           "bounds": bounds, "ordered_fingerprint": format!("{hash:016x}")})
}

fn value_summary(value: &Value) -> Json {
    match value {
        Value::Number(x) => {
            assert!(x.is_finite());
            json!({"number": x})
        }
        Value::Point(p) => {
            assert!(p.iter().all(|x| x.is_finite()));
            json!({"point": p})
        }
        Value::Curve(c) => {
            let mut hash = 14695981039346656037;
            let bounds = points_summary(&c.points, &mut hash);
            json!({"curve_display_points": c.points.len(), "closed": c.closed,
                   "bounds": bounds, "ordered_fingerprint": format!("{hash:016x}")})
        }
        Value::Mesh(m) => mesh_summary(m),
        Value::Surface(s) => json!({"surface_preview": mesh_summary(s.preview())}),
        Value::Solid(s) => json!({"solid_preview": mesh_summary(s.preview()), "volume":s.volume()}),
        Value::Brep(b) => json!({"brep_preview": mesh_summary(b.preview()), "faces": b.face_count(),
                                 "closed": b.is_closed()}),
        _ => json!({"kind_only":format!("{:?}", value.kind()),"weight":value.weight()}),
    }
}

fn export_summary(r: &persistence::ExportReport) -> Json {
    json!({"vertices":r.vertices,"triangles":r.triangles,"mesh_count":r.mesh_count,
        "open_edges":r.open_edges,"non_manifold_edges":r.non_manifold_edges,
        "non_manifold_vertices":r.non_manifold_vertices,"inconsistent_edges":r.inconsistent_edges,
        "duplicate_faces":r.duplicate_faces,"degenerate_triangles":r.degenerate_triangles,
        "skipped_values":r.skipped_values,"signed_volume_mm3":r.signed_volume_mm3,"bounds":r.bounds})
}

fn summary(tree: &Tree, kind: &str) -> Json {
    let branches: Vec<_> = tree.branches.iter().map(|(path, values)| {
        json!({"path":path,"values":values.iter().map(value_summary).collect::<Vec<_>>()})
    }).collect();
    let audit = if kind == "Mesh" || kind == "Brep" {
        match persistence::mesh_stats(std::slice::from_ref(tree)) {
            Ok(report) => export_summary(&report),
            Err(error) => json!({"unavailable":error}),
        }
    } else { Json::Null };
    json!({"kind":kind,"branches":branches,"items":tree.item_count(),"mesh_audit":audit})
}

#[cfg(target_os = "linux")]
fn peak_memory() -> Option<(u64, &'static str)> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let kib: u64 = status.lines().find_map(|line| line.strip_prefix("VmHWM:"))?
        .split_whitespace().next()?.parse().ok()?;
    Some((kib.checked_mul(1024)?, "linux_process_vm_hwm_bytes"))
}

#[cfg(target_os = "windows")]
fn peak_memory() -> Option<(u64, &'static str)> {
    use std::ffi::c_void;
    #[repr(C)]
    struct Counters {
        cb: u32,
        page_fault_count: u32,
        sizes: [usize; 8],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        #[link_name = "GetCurrentProcess"]
        fn get_current_process() -> *mut c_void;
        #[link_name = "K32GetProcessMemoryInfo"]
        fn get_process_memory_info(process: *mut c_void, counters: *mut Counters, size: u32) -> i32;
    }
    let size = std::mem::size_of::<Counters>() as u32;
    let mut counters = Counters { cb:size, page_fault_count:0, sizes:[0;8] };
    // SAFETY: current-process pseudo-handle; buffer matches PROCESS_MEMORY_COUNTERS layout.
    let ok = unsafe { get_process_memory_info(get_current_process(), &mut counters, size) };
    (ok != 0 && counters.sizes[0] > 0).then_some((counters.sizes[0] as u64, "windows_peak_working_set_bytes"))
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn peak_memory() -> Option<(u64, &'static str)> { None }

fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    assert_eq!(args.len(), 4, "input.morph case.json new-empty-output-directory");
    let case: Case = serde_json::from_slice(&std::fs::read(&args[2]).unwrap()).unwrap();
    let directory = Path::new(&args[3]);
    assert!(directory.is_dir() && directory.read_dir().unwrap().next().is_none());
    let mut times = BTreeMap::new();
    let mut project = timed(&mut times, "load_ms", || persistence::load(Path::new(&args[1]))).unwrap();
    let node_count = project.graph.nodes.len();
    let mut evaluator = Evaluator::default();
    let before = timed(&mut times, "cold_evaluate_ms", || evaluator.evaluate(&project.graph, &||false));
    let before_tree = checked(&before, &case, node_count);
    let before_oracle = oracle(&before, &case, case.expected_before);
    let before_summary = summary(before_tree, &case.kind);
    let warm = timed(&mut times, "warm_evaluate_ms", || evaluator.evaluate(&project.graph, &||false));
    checked(&warm, &case, node_count);
    assert!(before.outputs == warm.outputs, "warm cache changed outputs");
    let warm_cached = warm.cached;
    drop(warm);

    let node = project.graph.node_mut(case.edit_node).expect("edit node");
    assert!(!node.off && !node.inputs.contains_key(&case.parameter), "ineffective edit");
    let original = node.params.get(&case.parameter).copied().expect("explicit parameter");
    assert_ne!(original, case.value);
    node.params.insert(case.parameter.clone(), case.value);
    project.validate().unwrap();
    let edited = timed(&mut times, "edit_evaluate_ms", || evaluator.evaluate(&project.graph, &||false));
    let edited_tree = checked(&edited, &case, node_count);
    assert!(edited_tree != before_tree, "edit did not change terminal result");
    let edited_oracle = oracle(&edited, &case, case.expected_after);
    let edited_summary = timed(&mut times, "geometry_audit_ms", || summary(edited_tree, &case.kind));

    let path = directory.join("saved.morph");
    timed(&mut times, "save_ms", || persistence::save(&path, &project)).unwrap();
    let saved_bytes = std::fs::metadata(&path).unwrap().len();
    let loaded = timed(&mut times, "reload_ms", || persistence::load(&path)).unwrap();
    assert!(loaded == project, "native save/load changed project");
    let restored = timed(&mut times, "reload_evaluate_ms", || Evaluator::default().evaluate(&loaded.graph, &||false));
    checked(&restored, &case, node_count);
    assert!(restored.outputs == edited.outputs, "native roundtrip changed evaluated outputs");
    let stl = if case.stl {
        let path = directory.join("model.stl");
        let report = timed(&mut times, "stl_export_ms", || persistence::export_stl(&path, std::slice::from_ref(edited_tree))).unwrap();
        let mesh = timed(&mut times, "stl_reimport_ms", || import::parse_stl(&std::fs::read(&path).unwrap(), &||false)).unwrap();
        assert_eq!(mesh.triangles.len(), report.triangles);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 84 + 50 * report.triangles as u64);
        let imported = mesh_summary(&mesh);
        let actual: [[f64;3];2] = serde_json::from_value(imported["bounds"].clone()).unwrap();
        for (a,b) in actual.iter().flatten().zip(report.bounds.unwrap().iter().flatten()) {
            assert!((a-b).abs() <= 1e-5_f64.max(b.abs()*1e-6), "STL bounds changed");
        }
        json!({"export":export_summary(&report),"reimport":imported})
    } else { Json::Null };
    let peak = peak_memory();
    println!("{}",json!({"schema":1,"id":case.id,"status":"PASS","debug_assertions":cfg!(debug_assertions),
        "node_count":node_count,"computed_after_edit":edited.computed,"warm_cached":warm_cached,
        "times_ms":times,"saved_bytes":saved_bytes,
        "peak_rss_bytes":peak.map(|p|p.0),"memory_method":peak.map(|p|p.1),
        "before":before_summary,"edited":edited_summary,"before_oracle":before_oracle,
        "edited_oracle":edited_oracle,"stl":stl}));
}

