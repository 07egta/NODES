//! Single-document, headless process memory observations (not desktop/GPU RSS).
use nodes::{
    annotations::{add_group, add_note},
    engine::{Evaluation, Evaluator},
    model::{Graph, Mesh, NodeId, NodeKind, Tree, Value},
    persistence::{self, Project},
};
use serde_json::{Value as Json, json};
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
struct Profile {
    name: &'static str,
    nodes: usize,
    spheres: usize,
    baked: usize,
    side: u32,
}

fn profile(name: &str) -> Result<Profile, String> {
    match name {
        "medium" => Ok(Profile {
            name: "medium",
            nodes: 1024,
            spheres: 8,
            baked: 4,
            side: 32,
        }),
        "large" => Ok(Profile {
            name: "large",
            nodes: 8192,
            spheres: 32,
            baked: 8,
            side: 36,
        }),
        _ => Err("profile must be medium or large".into()),
    }
}

fn add(graph: &mut Graph, kind: NodeKind) -> Result<NodeId, String> {
    let i = graph.nodes.len();
    graph.add(kind, [(i % 32) as f32 * 180., (i / 32) as f32 * 140.])
}

fn grid(side: u32, offset: usize) -> Mesh {
    let vertices = (0..side)
        .flat_map(|y| (0..side).map(move |x| [f64::from(x), f64::from(y), offset as f64]))
        .collect();
    let mut triangles = Vec::new();
    for y in 0..side - 1 {
        for x in 0..side - 1 {
            let a = y * side + x;
            triangles.push([a, a + 1, a + side]);
            triangles.push([a + 1, a + side + 1, a + side]);
        }
    }
    Mesh {
        vertices,
        triangles,
    }
}

fn make_project(p: Profile) -> Result<Project, String> {
    let mut graph = Graph::default();
    let mut controls = Vec::new();
    for i in 0..(p.nodes - p.spheres - p.baked) / 4 {
        let n = add(&mut graph, NodeKind::Number)?;
        let number = graph.node_mut(n).unwrap();
        number.params.insert("value".into(), 20. + (i % 10) as f64);
        number.name = format!("Dimension {i}");
        number.preview = false;
        if i < 32 {
            controls.push(n);
        }
        for (kind, key) in [
            (NodeKind::Point, "x"),
            (NodeKind::Circle, "radius"),
            (NodeKind::Add, "a"),
        ] {
            let id = add(&mut graph, kind)?;
            graph.node_mut(id).unwrap().inputs.insert(key.into(), n);
        }
    }
    for i in 0..p.spheres {
        let id = add(&mut graph, NodeKind::Sphere)?;
        let node = graph.node_mut(id).unwrap();
        node.params.insert("radius".into(), 25. + i as f64);
        node.params.insert("segments".into(), 128.);
        node.params.insert("rings".into(), 64.);
    }
    for i in 0..p.baked {
        let id = add(&mut graph, NodeKind::Sphere)?;
        graph.node_mut(id).unwrap().name = format!("Stored mesh {i}");
        graph.bake_node(id, &Tree::single(Value::Mesh(Arc::new(grid(p.side, i)))))?;
    }
    add_group(&mut graph, &controls, "Dimensions")?;
    add_note(&mut graph, "Large project memory fixture", [0., -100.])?;
    let mut project = Project::new(format!("Memory {}", p.name), graph);
    project.controls = controls;
    project.validate()?;
    Ok(project)
}

fn check_project(project: &Project, p: Profile) {
    assert_eq!(project.name, format!("Memory {}", p.name));
    assert_eq!(project.graph.nodes.len(), p.nodes);
    assert_eq!(project.controls.len(), 32);
    assert_eq!(project.graph.groups.len(), 1);
    assert_eq!(project.graph.groups[0].name, "Dimensions");
    assert_eq!(
        project.graph.groups[0].color,
        nodes::annotations::GROUP_COLORS[0]
    );
    assert_eq!(project.graph.groups[0].nodes, project.controls);
    assert_eq!(project.graph.notes.len(), 1);
    assert_eq!(project.graph.notes[0].text, "Large project memory fixture");
    assert_eq!(
        project
            .graph
            .nodes
            .iter()
            .filter(|n| n.baked.is_some())
            .count(),
        p.baked
    );
    for (i, id) in project.controls.iter().enumerate() {
        let n = project.graph.node(*id).unwrap();
        assert_eq!(n.name, format!("Dimension {i}"));
        assert!(!n.preview);
        assert_eq!(n.params["value"], 20. + (i % 10) as f64);
    }
}

fn check_evaluation(project: &Project, result: &Evaluation, p: Profile) -> Json {
    assert!(!result.cancelled);
    assert_eq!(result.outputs.len(), p.nodes);
    assert_eq!(result.cached, 0);
    assert_eq!(result.computed, p.nodes);
    let (mut numbers, mut points, mut curves, mut meshes, mut vertices, mut triangles) =
        (0, 0, 0, 0, 0, 0);
    for (i, node) in project.graph.nodes.iter().enumerate() {
        let tree = result.outputs[&node.id]
            .as_ref()
            .unwrap_or_else(|error| panic!("node {} {:?}: {error}", node.id, node.kind));
        assert_eq!(tree.item_count(), 1);
        let item = tree.branches.values().next().unwrap().first().unwrap();
        match (node.kind, item) {
            (NodeKind::Number | NodeKind::Add, Value::Number(n)) => {
                let dimension = 20. + ((i / 4) % 10) as f64;
                let expected = if node.kind == NodeKind::Add {
                    dimension + 10.
                } else {
                    dimension
                };
                assert_eq!(*n, expected);
                numbers += 1;
            }
            (NodeKind::Point, Value::Point(v)) => {
                assert_eq!(*v, [20. + ((i / 4) % 10) as f64, 0., 0.]);
                points += 1;
            }
            (NodeKind::Circle, Value::Curve(c)) => {
                assert!(c.closed && !c.points.is_empty());
                curves += 1;
            }
            (NodeKind::Sphere, Value::Mesh(m)) => {
                if node.baked.is_some() {
                    let index = i - (p.nodes - p.baked);
                    assert_eq!(m.vertices.len(), (p.side * p.side) as usize);
                    assert_eq!(m.triangles.len(), (2 * (p.side - 1).pow(2)) as usize);
                    assert_eq!(m.vertices[0], [0., 0., index as f64]);
                    assert_eq!(m.triangles[0], [0, 1, p.side]);
                } else {
                    assert_eq!(m.vertices.len(), 128 * 63 + 2);
                    assert_eq!(m.triangles.len(), 2 * 128 * 63);
                }
                meshes += 1;
                vertices += m.vertices.len();
                triangles += m.triangles.len();
            }
            _ => panic!("unexpected output for {:?}", node.kind),
        }
    }
    let groups = (p.nodes - p.spheres - p.baked) / 4;
    assert_eq!(
        (numbers, points, curves, meshes),
        (2 * groups, groups, groups, p.spheres + p.baked)
    );
    json!({"numbers": numbers, "points": points, "curves": curves, "meshes": meshes,
        "vertices": vertices, "triangles": triangles, "computed": result.computed, "cached": result.cached})
}

#[cfg(target_os = "windows")]
mod platform {
    use serde_json::{Value, json};
    use std::{ffi::c_void, mem::size_of};

    // PROCESS_MEMORY_COUNTERS_EX and MEMORYSTATUSEX, pointer-width-correct.
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set: usize,
        working_set: usize,
        _quota_peak_paged_pool: usize,
        _quota_paged_pool: usize,
        _quota_peak_non_paged_pool: usize,
        _quota_non_paged_pool: usize,
        _pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
    }

    #[repr(C)]
    #[derive(Default)]
    struct Status {
        length: u32,
        memory_load: u32,
        total_phys: u64,
        avail_phys: u64,
        _total_page_file: u64,
        _avail_page_file: u64,
        _total_virtual: u64,
        _avail_virtual: u64,
        _avail_extended_virtual: u64,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        #[link_name = "GetCurrentProcess"]
        fn current_process() -> *mut c_void;
        #[link_name = "K32GetProcessMemoryInfo"]
        fn process_memory(process: *mut c_void, counters: *mut Counters, cb: u32) -> i32;
        #[link_name = "GlobalMemoryStatusEx"]
        fn global_memory(status: *mut Status) -> i32;
    }

    pub fn memory() -> Result<Value, String> {
        let cb = size_of::<Counters>() as u32;
        let mut counters = Counters {
            cb,
            ..Default::default()
        };
        let mut status = Status {
            length: size_of::<Status>() as u32,
            ..Default::default()
        };
        // SAFETY: both buffers are correctly sized, initialized repr(C) structs,
        // passed exclusively for the duration of the calls. The process handle is
        // the current process pseudo-handle and must not be closed.
        if unsafe { process_memory(current_process(), &mut counters, cb) } == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        // SAFETY: status is writable and its length was set above.
        if unsafe { global_memory(&mut status) } == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(json!({"working_set_bytes": counters.working_set,
            "peak_working_set_bytes": counters.peak_working_set,
            "private_commit_bytes": counters.private_usage,
            "peak_commit_bytes": counters.peak_pagefile_usage,
            "cumulative_page_faults": counters.page_fault_count,
            "physical_total_bytes": status.total_phys,
            "physical_available_bytes": status.avail_phys,
            "system_memory_load_percent": status.memory_load}))
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use serde_json::{Value, json};

    fn kib(text: &str, field: &str) -> Result<u64, String> {
        let line = text
            .lines()
            .find_map(|line| line.strip_prefix(field))
            .ok_or_else(|| format!("missing {field}"))?;
        let mut fields = line.split_whitespace();
        let n: u64 = fields
            .next()
            .ok_or("missing value")?
            .parse::<u64>()
            .map_err(|e| e.to_string())?;
        if fields.next() != Some("kB") {
            return Err(format!("unexpected unit for {field}"));
        }
        n.checked_mul(1024).ok_or_else(|| "counter overflow".into())
    }

    pub fn memory() -> Result<Value, String> {
        let process = std::fs::read_to_string("/proc/self/status").map_err(|e| e.to_string())?;
        let system = std::fs::read_to_string("/proc/meminfo").map_err(|e| e.to_string())?;
        Ok(json!({"working_set_bytes": kib(&process, "VmRSS:")?,
            "peak_working_set_bytes": kib(&process, "VmHWM:")?,
            "private_commit_bytes": null, "peak_commit_bytes": null,
            "physical_total_bytes": kib(&system, "MemTotal:")?,
            "physical_available_bytes": kib(&system, "MemAvailable:")?}))
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
mod platform {
    pub fn memory() -> Result<serde_json::Value, String> {
        Err("memory counters supported on Windows and Linux only".into())
    }
}

fn snapshot(stage: &str, elapsed: Duration) -> Result<Json, String> {
    Ok(
        json!({"stage": stage, "operation_ms": elapsed.as_secs_f64() * 1000.,
        "memory": platform::memory()?}),
    )
}

fn observe(path: &Path, p: Profile) -> Result<(), String> {
    let bytes = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    let mut samples = Vec::with_capacity(5);
    samples.push(snapshot("baseline", Duration::ZERO)?);
    let start = Instant::now();
    let project = persistence::load(path)?;
    samples.push(snapshot("loaded", start.elapsed())?);
    check_project(&project, p);
    let mut evaluator = Evaluator::default();
    let start = Instant::now();
    let result = evaluator.evaluate(&project.graph, &|| false);
    samples.push(snapshot("evaluated", start.elapsed())?);
    let counts = check_evaluation(&project, &result, p);
    let start = Instant::now();
    drop(result);
    drop(evaluator);
    drop(project);
    samples.push(snapshot("closed", start.elapsed())?);
    std::thread::sleep(Duration::from_secs(2));
    samples.push(snapshot("closed_after_2s", Duration::from_secs(2))?);
    let receipt = json!({"schema": 1, "scope": "headless_core", "profile": p.name,
        "source_sha": option_env!("NODES_MEMORY_SOURCE_SHA"),
        "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
        "logical_cpus": std::thread::available_parallelism().map_or(0, std::num::NonZeroUsize::get),
        "fixture_bytes": bytes, "nodes": p.nodes, "stored_meshes": p.baked,
        "counts": counts, "samples": samples});
    println!("{receipt}");
    Ok(())
}

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() != 4 {
        return Err("usage: large_project_memory generate|measure medium|large PATH".into());
    }
    let p = profile(args[2].to_str().ok_or("invalid profile")?)?;
    let path = Path::new(&args[3]);
    match args[1].to_str() {
        Some("generate") => {
            if path.exists() {
                return Err("refusing to overwrite existing fixture".into());
            }
            persistence::save(path, &make_project(p)?)
        }
        Some("measure") => observe(path, p),
        _ => Err("expected generate or measure".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_contains_distinct_valid_grid() {
        let m = grid(4, 7);
        assert_eq!((m.vertices.len(), m.triangles.len()), (16, 18));
        assert_eq!(m.vertices[15], [3., 3., 7.]);
        assert_eq!(m.triangles[17], [11, 15, 14]);
    }
}
