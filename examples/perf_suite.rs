//! Fixed, opt-in release workloads; one process per case for peak RSS isolation.
//! The runner copies this exact source into both compared revisions.
use nodes::curve_geometry::NurbsCurve;
use nodes::data_tree;
use nodes::engine::{Evaluation, Evaluator};
use nodes::kernel_bridge as kb;
use nodes::kernel_ops;
use nodes::mesh_fabrication;
use nodes::model::{Graph, Mesh, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{self, Project};
use nodes::surface_kernel::NurbsSurface;
use serde_json::{Value as Json, json};
use std::hint::black_box;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

fn measure<T>(
    samples: usize,
    warmups: usize,
    mut operation: impl FnMut() -> T,
    mut validate: impl FnMut(&T),
) -> Vec<f64> {
    let mut times = Vec::with_capacity(samples);
    for i in 0..samples + warmups {
        let start = Instant::now();
        let result = black_box(operation());
        let ms = start.elapsed().as_secs_f64() * 1000.;
        validate(&result);
        if i >= warmups {
            times.push(ms);
        }
    }
    times
}

fn chain(n: usize) -> Graph {
    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph.add(NodeKind::Add, [200., 0.]).unwrap();
    let mut number = graph.nodes[0].clone();
    number.params.insert("value".into(), 2.);
    let mut add = graph.nodes[1].clone();
    add.params.insert("b".into(), 1.);
    graph.nodes = (0..n)
        .map(|i| {
            let mut node = if i == 0 { number.clone() } else { add.clone() };
            node.id = i as NodeId;
            if i > 0 {
                node.inputs.insert("a".into(), (i - 1) as NodeId);
            }
            node
        })
        .collect();
    graph.next_id = n as NodeId;
    graph.validate().unwrap();
    graph
}

fn check_eval(e: &Evaluation, n: usize, cached: usize) {
    assert!(!e.cancelled);
    assert_eq!((e.computed, e.cached), (n - cached, cached));
    assert_eq!(e.outputs.len(), n);
    assert!(e.outputs.values().all(Result::is_ok));
    let value = e.outputs[&((n - 1) as NodeId)]
        .as_ref()
        .unwrap()
        .branches[&vec![0]][0]
        .number()
        .unwrap();
    assert_eq!(value, n as f64 + 1.);
}

fn knots(n: usize) -> Vec<f64> {
    let mut k = vec![0.; 4];
    k.extend((1..n - 3).map(|i| i as f64 / (n - 3) as f64));
    k.extend([1.; 4]);
    k
}

fn greville(k: &[f64], n: usize) -> Vec<f64> {
    (0..n)
        .map(|i| (k[i + 1] + k[i + 2] + k[i + 3]) / 3.)
        .collect()
}

fn near(a: f64, b: f64) {
    assert!(a.is_finite() && (a - b).abs() <= 1e-8 * b.abs().max(1.));
}

fn grid(n: usize) -> Mesh {
    let mut mesh = Mesh::default();
    for y in 0..=n {
        for x in 0..=n {
            mesh.vertices.push([x as f64, y as f64, 0.]);
        }
    }
    for y in 0..n {
        for x in 0..n {
            let a = (y * (n + 1) + x) as u32;
            let b = a + 1;
            let c = a + (n + 1) as u32;
            mesh.triangles.extend([[a, b, c + 1], [a, c + 1, c]]);
        }
    }
    mesh
}

fn check_area(result: &(f64, [f64; 3]), side: usize) {
    near(result.0, (side * side) as f64);
    near(result.1[0], side as f64 / 2.);
    near(result.1[1], side as f64 / 2.);
    near(result.1[2], 0.);
}

fn run(
    case: &str,
    scale: usize,
    samples: usize,
    warmups: usize,
    dir: &Path,
) -> (Json, Vec<f64>) {
    let n = [100, 1_000, 10_000][scale];
    let side = [16, 128, 400][scale];
    let stop = &|| false;
    match case {
        "engine_cold" | "engine_warm" => {
            let graph = chain(n);
            let mut evaluator = Evaluator::default();
            let warm = case == "engine_warm";
            if warm {
                check_eval(&evaluator.evaluate(&graph, stop), n, 0);
            }
            let timings = measure(
                samples,
                warmups,
                || {
                    if warm {
                        evaluator.evaluate(&graph, stop)
                    } else {
                        Evaluator::default().evaluate(&graph, stop)
                    }
                },
                |e| check_eval(e, n, if warm { n } else { 0 }),
            );
            (json!({"nodes": n, "warm_cache": warm}), timings)
        }
        "tree_lookup" | "tree_flatten" => {
            let count = [64, 1_024, 16_000][scale];
            let tree = Tree {
                branches: (0..count)
                    .map(|i| (vec![7, i as u32], vec![Value::Number(i as f64)]))
                    .collect(),
            };
            let times = if case == "tree_lookup" {
                measure(
                    samples,
                    warmups,
                    || {
                        (0..count)
                            .map(|i| {
                                data_tree::branch(black_box(&tree), &[7, i as u32])
                                    .unwrap()[0]
                                    .number()
                                    .unwrap()
                            })
                            .sum::<f64>()
                    },
                    |sum| assert_eq!(*sum, (count * (count - 1) / 2) as f64),
                )
            } else {
                measure(
                    samples,
                    warmups,
                    || data_tree::flatten(black_box(&tree)).unwrap(),
                    |flat| {
                        assert_eq!(flat.branches.len(), 1);
                        let values = &flat.branches[&vec![0]];
                        assert_eq!(values.len(), count);
                        for (i, v) in values.iter().enumerate() {
                            assert_eq!(v.number().unwrap(), i as f64);
                        }
                    },
                )
            };
            (json!({"branches": count, "items": count}), times)
        }
        "nurbs_curve" => {
            let controls = [4, 64, 1_024][scale];
            let count = [128, 2_048, 16_384][scale];
            let k = knots(controls);
            let points = greville(&k, controls)
                .into_iter()
                .map(|x| [x, 2. * x, 0.])
                .collect();
            let curve = NurbsCurve::new(3, points, vec![1.; controls], k).unwrap();
            let times = measure(
                samples,
                warmups,
                || {
                    (0..count)
                        .map(|i| {
                            let t = i as f64 / (count - 1) as f64;
                            curve.point(black_box(t)).unwrap()
                        })
                        .collect::<Vec<_>>()
                },
                |points| {
                    for (i, p) in points.iter().enumerate() {
                        let t = i as f64 / (count - 1) as f64;
                        near(p[0], t);
                        near(p[1], 2. * t);
                        near(p[2], 0.);
                    }
                },
            );
            (json!({"controls": controls, "evaluations": count}), times)
        }
        "nurbs_surface" => {
            let controls = [4, 8, 32][scale];
            let steps = [8, 32, 128][scale];
            let k = knots(controls);
            let coords = greville(&k, controls);
            let points = coords
                .iter()
                .flat_map(|&u| coords.iter().map(move |&v| [u, v, 0.]))
                .collect();
            let surface = NurbsSurface::new(
                controls,
                controls,
                3,
                3,
                k.clone(),
                k,
                points,
                vec![1.; controls * controls],
            )
            .unwrap();
            let times = measure(
                samples,
                warmups,
                || {
                    (0..steps * steps)
                        .map(|i| {
                            let u = (i / steps) as f64 / (steps - 1) as f64;
                            let v = (i % steps) as f64 / (steps - 1) as f64;
                            surface.evaluate(black_box(u), black_box(v)).unwrap()
                        })
                        .collect::<Vec<_>>()
                },
                |points| {
                    for (i, p) in points.iter().enumerate() {
                        near(p.point[0], (i / steps) as f64 / (steps - 1) as f64);
                        near(p.point[1], (i % steps) as f64 / (steps - 1) as f64);
                        near(p.point[2], 0.);
                        near(p.du[0], 1.);
                        near(p.dv[1], 1.);
                    }
                },
            );
            (json!({"controls_per_axis": controls, "grid": steps}), times)
        }
        "intersection" | "boolean" => {
            // Scale by independent pairs, not by changing the geometry tolerance.
            let pairs = [1, 2, 4][scale];
            let a = kb::box_solid(10., 10., 10., stop).unwrap();
            let b = kb::translate(&a, [5., 3., 2.], stop).unwrap();
            let times = if case == "intersection" {
                measure(
                    samples,
                    warmups,
                    || {
                        (0..pairs)
                            .map(|_| kernel_ops::exact_intersection(&a, &b, stop).unwrap())
                            .collect::<Vec<_>>()
                    },
                    |results| {
                        for curves in results {
                            assert!(!curves.is_empty(), "expected transverse intersection");
                            for curve in curves {
                                assert!(curve.points.len() >= 2);
                                for p in &curve.points {
                                    assert!(p.iter().all(|v| v.is_finite()));
                                    // Every sampled edge lies within the overlap box.
                                    assert!((-1e-7..=5.0000001).contains(&p[0]));
                                    assert!((-2.0000001..=5.0000001).contains(&p[1]));
                                    assert!((1.9999999..=10.0000001).contains(&p[2]));
                                }
                            }
                        }
                    },
                )
            } else {
                measure(
                    samples,
                    warmups,
                    || {
                        (0..pairs)
                            .map(|_| kb::boolean(&a, &b, kb::Bool::Intersection, stop).unwrap())
                            .collect::<Vec<_>>()
                    },
                    |solids| {
                        for solid in solids {
                            assert!(solid.is_closed() && solid.native_is_closed());
                            near(solid.volume().unwrap(), 280.);
                        }
                    },
                )
            };
            (json!({"pairs": pairs, "shape": "offset 10mm boxes"}), times)
        }
        "mesh_area" | "mesh_topology" => {
            let mesh = grid(side);
            let times = if case == "mesh_area" {
                measure(
                    samples,
                    warmups,
                    || mesh_fabrication::area_center(black_box(&mesh), stop).unwrap(),
                    |result| check_area(result, side),
                )
            } else {
                measure(
                    samples,
                    warmups,
                    || mesh_fabrication::audit(black_box(&mesh), stop).unwrap(),
                    |audit| {
                        assert_eq!(
                            *audit,
                            mesh_fabrication::Audit {
                                boundary_edges: 4 * side,
                                ..Default::default()
                            }
                        );
                    },
                )
            };
            (json!({"vertices": mesh.vertices.len(), "triangles": mesh.triangles.len()}), times)
        }
        "project_save" | "project_load" => {
            let project = Project::new("fixed benchmark", chain(n));
            let path = dir.join("fixture.morph");
            persistence::save(&path, &project).unwrap();
            let size = std::fs::metadata(&path).unwrap().len();
            let times = if case == "project_save" {
                measure(
                    samples,
                    warmups,
                    || persistence::save(&path, black_box(&project)).unwrap(),
                    |_| assert!(persistence::load(&path).unwrap() == project),
                )
            } else {
                measure(
                    samples,
                    warmups,
                    || persistence::load(black_box(&path)).unwrap(),
                    |loaded| assert!(loaded == &project),
                )
            };
            (json!({"nodes": n, "bytes": size}), times)
        }
        "stl_write" | "stl_read" => {
            let mesh = grid(side);
            let triangles = mesh.triangles.len();
            let tree = [Tree::single(Value::Mesh(Arc::new(mesh)))];
            let path = dir.join("fixture.stl");
            persistence::export_stl(&path, &tree).unwrap();
            let size = std::fs::metadata(&path).unwrap().len();
            let path_str = path.to_str().unwrap();
            let check = |m: &Mesh| {
                assert_eq!(m.triangles.len(), triangles);
                check_area(&mesh_fabrication::area_center(m, stop).unwrap(), side);
            };
            let times = if case == "stl_write" {
                measure(
                    samples,
                    warmups,
                    || persistence::export_stl(&path, black_box(&tree)).unwrap(),
                    |report| {
                        assert_eq!(report.triangles, triangles);
                        check(&nodes::import::read_file(path_str, stop).unwrap());
                    },
                )
            } else {
                measure(
                    samples,
                    warmups,
                    || nodes::import::read_file(black_box(path_str), stop).unwrap(),
                    check,
                )
            };
            (json!({"triangles": triangles, "bytes": size}), times)
        }
        _ => panic!("unknown benchmark case"),
    }
}

// Process-local OS high-water mark. This includes setup and validation but not GPU VRAM.
#[cfg(target_os = "linux")]
fn peak_memory() -> Option<(u64, &'static str)> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
    let mut fields = line.split_whitespace();
    fields.next()?;
    let kib: u64 = fields.next()?.parse().ok()?;
    if fields.next()? != "kB" || kib == 0 {
        return None;
    }
    Some((kib.checked_mul(1024)?, "Linux VmHWM (bytes)"))
}

#[cfg(target_os = "windows")]
fn peak_memory() -> Option<(u64, &'static str)> {
    use std::ffi::c_void;

    // PROCESS_MEMORY_COUNTERS, as defined by the Windows SDK.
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
        fn get_process_memory_info(
            process: *mut c_void,
            counters: *mut Counters,
            size: u32,
        ) -> i32;
    }

    let size = std::mem::size_of::<Counters>() as u32;
    let mut counters = Counters {
        cb: size,
        page_fault_count: 0,
        sizes: [0; 8],
    };
    // SAFETY: the pseudo-handle is the current process; the writable buffer
    // matches the documented C layout and is valid for exactly size bytes.
    let ok = unsafe { get_process_memory_info(get_current_process(), &mut counters, size) };
    (ok != 0 && counters.sizes[0] > 0)
        .then_some((counters.sizes[0] as u64, "Windows PeakWorkingSetSize (bytes)"))
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn peak_memory() -> Option<(u64, &'static str)> {
    None
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    assert_eq!(args.len(), 6, "case scale samples warmups new-empty-directory");
    let scale: usize = args[2].parse().unwrap();
    let samples: usize = args[3].parse().unwrap();
    let warmups: usize = args[4].parse().unwrap();
    assert!(scale < 3 && (1..=201).contains(&samples) && warmups <= 20);
    let dir = Path::new(&args[5]);
    assert!(dir.is_dir() && dir.read_dir().unwrap().next().is_none());
    let (fixture, times) = run(&args[1], scale, samples, warmups, dir);
    assert_eq!(times.len(), samples);
    assert!(times.iter().all(|t| t.is_finite() && *t > 0.));
    let peak = peak_memory();
    println!(
        "{}",
        json!({
            "schema": 1,
            "case": args[1],
            "scale": scale,
            "fixture": fixture,
            "samples_ms": times,
            "warmups": warmups,
            "debug_assertions": cfg!(debug_assertions),
            "peak_rss_bytes": peak.map(|value| value.0),
            "memory_method": peak.map(|value| value.1),
            "status": "MEASURED"
        })
    );
}
