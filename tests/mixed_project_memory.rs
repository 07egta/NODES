//! One open/evaluate/close cycle per fresh process; not a soak or cache benchmark.
#![cfg(any(target_os = "windows", target_os = "linux"))]

use nodes::annotations::{Group, Note};
use nodes::diagnostics;
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, Mesh, Node, NodeKind, Tree, Value};
use nodes::persistence::{self, Project};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy)]
struct Scale {
    nodes: usize,
    points: usize,
    circles: usize,
    spheres: usize,
    baked: usize,
}

fn scale(name: &str) -> Scale {
    match name {
        "medium" => Scale {
            nodes: 1_000,
            points: 32,
            circles: 8,
            spheres: 16,
            baked: 1,
        },
        "large" => Scale {
            nodes: 10_000,
            points: 256,
            circles: 64,
            spheres: 128,
            baked: 2,
        },
        _ => panic!("unknown fixture: {name}"),
    }
}

const SIDE: usize = 64;
const SEGMENTS: usize = 64;
const RINGS: usize = 32;

fn add(graph: &mut Graph, kind: NodeKind) -> &mut Node {
    let i = graph.nodes.len();
    graph
        .add(kind, [(i % 100) as f32 * 200., (i / 100) as f32 * 120.])
        .unwrap();
    graph.nodes.last_mut().unwrap()
}

fn grid(offset: f64) -> Mesh {
    let mut mesh = Mesh::default();
    for y in 0..SIDE {
        for x in 0..SIDE {
            mesh.vertices.push([offset + x as f64, y as f64, 0.]);
        }
    }
    for y in 0..SIDE - 1 {
        for x in 0..SIDE - 1 {
            let a = (y * SIDE + x) as u32;
            let b = a + 1;
            let c = a + SIDE as u32;
            let d = c + 1;
            mesh.triangles.extend([[a, b, d], [a, d, c]]);
        }
    }
    mesh
}

fn fixture(name: &str) -> Project {
    let s = scale(name);
    let mut graph = Graph::default();
    let scalar_count = s.nodes - s.points - s.circles - s.spheres - s.baked;
    for i in 0..scalar_count {
        if i % 2 == 0 {
            add(&mut graph, NodeKind::Number)
                .params
                .insert("value".into(), (i % 100) as f64);
        } else {
            let node = add(&mut graph, NodeKind::Add);
            node.inputs.insert("a".into(), node.id - 1);
            node.params.insert("b".into(), 2.);
        }
    }
    for i in 0..s.points {
        add(&mut graph, NodeKind::Point)
            .params
            .insert("x".into(), i as f64);
    }
    for _ in 0..s.circles {
        add(&mut graph, NodeKind::Circle);
    }
    for _ in 0..s.spheres {
        let node = add(&mut graph, NodeKind::Sphere);
        node.params.insert("segments".into(), SEGMENTS as f64);
        node.params.insert("rings".into(), RINGS as f64);
    }
    for i in 0..s.baked {
        let id = add(&mut graph, NodeKind::Sphere).id;
        let mesh = Arc::new(grid((i * SIDE) as f64));
        graph.bake_node(id, &Tree::single(Value::Mesh(mesh))).unwrap();
    }
    graph.nodes[0].name = "入力・memory".into();
    graph.nodes[0].preview = false;
    graph.groups.push(Group {
        name: "混合形状".into(),
        color: [92, 160, 140],
        nodes: vec![0, 1, (s.nodes - 1) as u64],
    });
    graph.notes.push(Note {
        text: "属性の保持".into(),
        position: [-120., 40.],
    });
    let mut project = Project::new(format!("mixed-{name}"), graph);
    project.controls.push(0);
    project.validate().unwrap();
    project
}

fn check_loaded(project: &Project, name: &str) {
    let s = scale(name);
    assert_eq!(project.name, format!("mixed-{name}"));
    assert_eq!(project.graph.nodes.len(), s.nodes);
    assert_eq!(project.graph.nodes[0].name, "入力・memory");
    assert!(!project.graph.nodes[0].preview);
    assert_eq!(project.controls, [0]);
    let [group] = project.graph.groups.as_slice() else {
        panic!("missing group");
    };
    assert_eq!(group.name, "混合形状");
    assert_eq!(group.color, [92, 160, 140]);
    assert_eq!(group.nodes, [0, 1, (s.nodes - 1) as u64]);
    let [note] = project.graph.notes.as_slice() else {
        panic!("missing note");
    };
    assert_eq!(note.text, "属性の保持");
    assert_eq!(note.position, [-120., 40.]);
    assert_eq!(
        project
            .graph
            .nodes
            .iter()
            .filter(|node| node.baked.is_some())
            .count(),
        s.baked
    );
}

fn check_evaluated(project: &Project, result: &Evaluation, name: &str) -> (usize, usize) {
    let s = scale(name);
    assert!(!result.cancelled);
    assert_eq!(result.outputs.len(), s.nodes);
    assert_eq!((result.computed, result.cached), (s.nodes, 0));
    let mut vertices = 0;
    let mut triangles = 0;
    let mut kinds = [0; 4];
    for node in &project.graph.nodes {
        let tree = result.outputs[&node.id]
            .as_ref()
            .unwrap_or_else(|error| panic!("node {}: {error}", node.id));
        assert_eq!(tree.item_count(), 1);
        let [item] = tree.branches.values().next().unwrap().as_slice() else {
            panic!("missing output for {}", node.id);
        };
        match (node.kind, item) {
            (NodeKind::Number, Value::Number(value)) => {
                assert_eq!(*value, (node.id % 100) as f64);
            }
            (NodeKind::Add, Value::Number(value)) => {
                assert_eq!(*value, ((node.id - 1) % 100) as f64 + 2.);
            }
            (NodeKind::Point, Value::Point(point)) => {
                assert_eq!(*point, [node.params["x"], 0., 0.]);
                kinds[0] += 1;
            }
            (NodeKind::Circle, Value::Curve(curve)) => {
                assert!(!curve.points.is_empty());
                assert!(curve.geometry.is_some());
                kinds[1] += 1;
            }
            (NodeKind::Sphere, Value::Mesh(mesh)) => {
                if node.baked.is_some() {
                    assert_eq!(mesh.vertices.len(), SIDE * SIDE);
                    assert_eq!(mesh.triangles.len(), 2 * (SIDE - 1) * (SIDE - 1));
                    let offset = (kinds[3] * SIDE) as f64;
                    for (i, vertex) in mesh.vertices.iter().enumerate() {
                        assert_eq!(
                            *vertex,
                            [offset + (i % SIDE) as f64, (i / SIDE) as f64, 0.]
                        );
                    }
                    for (i, pair) in mesh.triangles.chunks_exact(2).enumerate() {
                        let a = (i / (SIDE - 1) * SIDE + i % (SIDE - 1)) as u32;
                        let b = a + 1;
                        let c = a + SIDE as u32;
                        let d = c + 1;
                        assert_eq!(pair, [[a, b, d], [a, d, c]]);
                    }
                    kinds[3] += 1;
                } else {
                    assert_eq!(mesh.vertices.len(), SEGMENTS * (RINGS - 1) + 2);
                    assert_eq!(mesh.triangles.len(), 2 * SEGMENTS * (RINGS - 1));
                    assert_eq!(mesh.vertices[0][2], node.params["radius"]);
                    kinds[2] += 1;
                }
                vertices += mesh.vertices.len();
                triangles += mesh.triangles.len();
            }
            _ => panic!("unexpected output type for node {}", node.id),
        }
    }
    assert_eq!(kinds, [s.points, s.circles, s.spheres, s.baked]);
    (vertices, triangles)
}

#[derive(serde::Serialize)]
struct Memory {
    resident_bytes: u64,
    peak_resident_bytes: u64,
    private_commit_bytes: Option<u64>,
    physical_total_bytes: u64,
    physical_available_bytes: u64,
}

#[cfg(target_os = "windows")]
fn memory() -> Memory {
    use std::ffi::c_void;
    use std::mem::size_of;

    #[repr(C)]
    #[derive(Default)]
    struct ProcessCountersEx {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
    }

    #[repr(C)]
    #[derive(Default)]
    struct MemoryStatusEx {
        length: u32,
        memory_load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page_file: u64,
        avail_page_file: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended_virtual: u64,
    }

    #[link(name = "psapi")]
    unsafe extern "system" {
        #[link_name = "GetProcessMemoryInfo"]
        fn get_process_memory_info(
            process: *mut c_void,
            counters: *mut ProcessCountersEx,
            cb: u32,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        #[link_name = "GetCurrentProcess"]
        fn get_current_process() -> *mut c_void;
        #[link_name = "GlobalMemoryStatusEx"]
        fn global_memory_status_ex(status: *mut MemoryStatusEx) -> i32;
    }

    let mut counters = ProcessCountersEx {
        cb: size_of::<ProcessCountersEx>() as u32,
        ..Default::default()
    };
    let mut status = MemoryStatusEx {
        length: size_of::<MemoryStatusEx>() as u32,
        ..Default::default()
    };
    // SAFETY: documented Win32 layouts; sizes match the writable structs, and
    // GetCurrentProcess returns a valid pseudo-handle requiring no close.
    unsafe {
        let cb = counters.cb;
        assert_ne!(
            get_process_memory_info(get_current_process(), &mut counters, cb),
            0,
            "{}",
            std::io::Error::last_os_error()
        );
        assert_ne!(
            global_memory_status_ex(&mut status),
            0,
            "{}",
            std::io::Error::last_os_error()
        );
    }
    Memory {
        resident_bytes: counters.working_set_size as u64,
        peak_resident_bytes: counters.peak_working_set_size as u64,
        private_commit_bytes: Some(counters.private_usage as u64),
        physical_total_bytes: status.total_phys,
        physical_available_bytes: status.avail_phys,
    }
}

#[cfg(target_os = "linux")]
fn memory() -> Memory {
    fn kib(text: &str, key: &str) -> u64 {
        let line = text
            .lines()
            .find_map(|line| line.strip_prefix(key))
            .unwrap_or_else(|| panic!("missing counter {key}"));
        let mut parts = line.split_whitespace();
        let value = parts.next().unwrap().parse::<u64>().unwrap();
        assert_eq!(parts.next(), Some("kB"));
        value * 1024
    }
    let process = std::fs::read_to_string("/proc/self/status").unwrap();
    let system = std::fs::read_to_string("/proc/meminfo").unwrap();
    Memory {
        resident_bytes: kib(&process, "VmRSS:"),
        peak_resident_bytes: kib(&process, "VmHWM:"),
        private_commit_bytes: None,
        physical_total_bytes: kib(&system, "MemTotal:"),
        physical_available_bytes: kib(&system, "MemAvailable:"),
    }
}

fn sample(name: &str, phase: &str, started: Instant) {
    let counters = memory();
    assert!(counters.resident_bytes > 0);
    assert!(counters.physical_total_bytes > 0);
    assert!(counters.physical_available_bytes <= counters.physical_total_bytes);
    println!(
        "MIXED_MEMORY {}",
        json!({
            "fixture": name,
            "phase": phase,
            "elapsed_ms": started.elapsed().as_secs_f64() * 1000.,
            "memory": counters,
        })
    );
}

fn measure(path: &Path, name: &str) {
    let bytes = std::fs::metadata(path).unwrap().len();
    assert!(bytes > 0 && bytes <= persistence::MAX_PROJECT_BYTES as u64);
    let s = scale(name);
    println!(
        "MIXED_CONTEXT {}",
        json!({
            "fixture": name,
            "file_bytes": bytes,
            "nodes": s.nodes,
            "points": s.points,
            "circles": s.circles,
            "generated_meshes": s.spheres,
            "fixed_meshes": s.baked,
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "debug_assertions": cfg!(debug_assertions),
            "logical_cpus": std::thread::available_parallelism().unwrap().get(),
            "checkout_sha": std::env::var("NODES_MEMORY_SHA").ok(),
            "github_sha": std::env::var("GITHUB_SHA").ok(),
            "pid": std::process::id(),
        })
    );

    let mut evaluator = Evaluator::default();
    let started = Instant::now();
    sample(name, "baseline", started);
    let project = persistence::load(path).unwrap();
    sample(name, "loaded", started);
    check_loaded(&project, name);

    // Mirror the desktop worker's owned graph request and diagnostics. The
    // UI's accepted project stays alive throughout evaluation.
    let request = project.graph.clone();
    let result = evaluator.evaluate(&request, &|| false);
    let report = diagnostics::diagnose(&request, &result);
    drop(request);
    sample(name, "evaluated", started);
    let (vertices, triangles) = check_evaluated(&project, &result, name);
    println!(
        "MIXED_CONTENT {}",
        json!({
            "fixture": name,
            "vertices": vertices,
            "triangles": triangles,
            "computed": result.computed,
            "cached": result.cached,
        })
    );

    // Close the work, not the process. The real desktop New action queues an
    // empty graph on the same worker; do not drop/reset the evaluator itself.
    drop(report);
    drop(result);
    drop(project);
    sample(name, "closed_before_empty_evaluation", started);
    let empty = Graph::default();
    let empty_result = evaluator.evaluate(&empty, &|| false);
    assert!(!empty_result.cancelled);
    assert!(empty_result.outputs.is_empty());
    let empty_report = diagnostics::diagnose(&empty, &empty_result);
    sample(name, "closed_after_empty_evaluation", started);
    std::thread::sleep(Duration::from_secs(1));
    sample(name, "closed_settled_1s", started);
    std::hint::black_box((&evaluator, &empty_result, &empty_report));
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn child(mode: &str, name: &str, path: &Path) {
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "mixed_project_memory_child",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("NODES_MIXED_MEMORY_MODE", mode)
        .env("NODES_MIXED_MEMORY_SCALE", name)
        .env("NODES_MIXED_MEMORY_PATH", path)
        .status()
        .unwrap();
    assert!(status.success(), "{mode}/{name}: {status}");
}

#[test]
fn mixed_project_memory_child() {
    let Ok(mode) = std::env::var("NODES_MIXED_MEMORY_MODE") else {
        return;
    };
    let name = std::env::var("NODES_MIXED_MEMORY_SCALE").unwrap();
    let path = PathBuf::from(std::env::var_os("NODES_MIXED_MEMORY_PATH").unwrap());
    match mode.as_str() {
        "generate" => {
            assert!(!path.exists());
            let project = fixture(&name);
            persistence::save(&path, &project).unwrap();
            assert_eq!(persistence::load(&path).unwrap(), project);
        }
        "measure" => measure(&path, &name),
        _ => panic!("unknown child mode"),
    }
}

#[test]
fn mixed_project_memory_lifecycle() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "nodes-mixed-memory-{}-{nonce}",
        std::process::id()
    ));
    std::fs::create_dir(&path).unwrap();
    let scratch = Scratch(path);
    for name in ["medium", "large"] {
        let path = scratch.0.join(format!("{name}.morph"));
        child("generate", name, &path);
        child("measure", name, &path);
    }
}
