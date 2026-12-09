//! Cold legacy Evaluator: one Series source, independent Add consumers.
//! cargo run --release --locked --example cold_connected_fanout
//! All timing samples use a new Evaluator; graph construction and oracles are excluded.
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, NodeId, NodeKind};
use serde_json::json;
use std::time::Instant;

const WIDTHS: [usize; 5] = [4, 32, 128, 512, 1024];
const ITEMS: [usize; 3] = [1, 64, 256];
const CAPS: [usize; 4] = [1, 2, 4, 8];
const TRIALS: usize = 11;

// Measure the whole process (including helper threads), not summed node wall times.
// The OS calls are isolated in this example and do not change the evaluator.
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
fn cpu_seconds() -> f64 {
    use std::os::raw::{c_int, c_long};
    #[repr(C)]
    struct Timespec {
        seconds: c_long,
        nanoseconds: c_long,
    }
    unsafe extern "C" {
        fn clock_gettime(clock: c_int, time: *mut Timespec) -> c_int;
    }
    let mut time = Timespec {
        seconds: 0,
        nanoseconds: 0,
    };
    // SAFETY: Linux CLOCK_PROCESS_CPUTIME_ID is 2; the writable timespec
    // has the native 64-bit Linux ABI and lives through the call.
    assert_eq!(unsafe { clock_gettime(2, &mut time) }, 0);
    time.seconds as f64 + time.nanoseconds as f64 * 1e-9
}

#[cfg(windows)]
fn cpu_seconds() -> f64 {
    use std::ffi::c_void;
    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    impl FileTime {
        fn ticks(&self) -> u64 {
            (u64::from(self.high) << 32) | u64::from(self.low)
        }
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetProcessTimes(
            process: *mut c_void,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
    }
    let (mut creation, mut exit, mut kernel, mut user) = (
        FileTime::default(),
        FileTime::default(),
        FileTime::default(),
        FileTime::default(),
    );
    // SAFETY: the pseudo-handle belongs to this process and needs no close.
    // Each distinct writable FILETIME has the Windows ABI and is initialized.
    let ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    assert_ne!(ok, 0, "GetProcessTimes failed");
    (kernel.ticks() + user.ticks()) as f64 * 1e-7
}

#[cfg(not(any(windows, all(target_os = "linux", target_pointer_width = "64"))))]
fn cpu_seconds() -> f64 {
    panic!("process CPU clock not implemented for this platform");
}

fn fixture(width: usize, items: usize) -> (Graph, NodeId, Vec<NodeId>) {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Series, [0., 0.]).unwrap();
    graph.node_mut(source).unwrap().params.extend([
        ("start".into(), 3.),
        ("step".into(), 2.),
        ("count".into(), items as f64),
    ]);
    let mut leaves = Vec::with_capacity(width);
    for i in 0..width {
        let id = graph.add(NodeKind::Add, [200., i as f32]).unwrap();
        graph
            .node_mut(id)
            .unwrap()
            .params
            .insert("b".into(), (i + 1) as f64);
        graph.connect(source, id, "a").unwrap();
        leaves.push(id);
    }
    graph.validate().unwrap();
    assert_eq!(graph.nodes.len(), width + 1);
    (graph, source, leaves)
}

fn check(eval: &Evaluation, source: NodeId, leaves: &[NodeId], items: usize) {
    let nodes = leaves.len() + 1;
    assert!(!eval.cancelled);
    assert_eq!((eval.computed, eval.cached), (nodes, 0));
    assert_eq!(eval.outputs.len(), nodes);
    assert_eq!(eval.node_timings.len(), nodes);
    assert!(eval.node_timings.values().all(|timing| !timing.cached));
    for (id, offset) in std::iter::once((source, 0)).chain(
        leaves
            .iter()
            .enumerate()
            .map(|(i, &id)| (id, i + 1)),
    ) {
        let tree = eval.outputs[&id].as_ref().unwrap();
        assert_eq!(tree.branches.len(), 1);
        let branch = &tree.branches[&vec![0]];
        assert_eq!(branch.len(), items);
        for (i, value) in branch.iter().enumerate() {
            assert_eq!(value.number().unwrap(), (3 + 2 * i + offset) as f64);
        }
    }
}

#[derive(Clone, Copy)]
struct Sample {
    wall_ms: f64,
    cpu_ms: f64,
}

fn sample(graph: &Graph, source: NodeId, leaves: &[NodeId], items: usize, cap: usize) -> Sample {
    let mut evaluator = Evaluator::default();
    evaluator.set_max_threads(cap);
    let cpu_before = cpu_seconds();
    let start = Instant::now();
    let result = evaluator.evaluate(graph, &|| false);
    let wall_ms = start.elapsed().as_secs_f64() * 1000.;
    let cpu_ms = (cpu_seconds() - cpu_before) * 1000.;
    assert!(wall_ms.is_finite() && wall_ms > 0.);
    assert!(cpu_ms.is_finite() && cpu_ms >= 0.);
    check(&result, source, leaves, items);
    Sample { wall_ms, cpu_ms }
}

fn median(samples: &[Sample]) -> f64 {
    let mut wall: Vec<_> = samples.iter().map(|sample| sample.wall_ms).collect();
    wall.sort_by(f64::total_cmp);
    wall[wall.len() / 2]
}

fn main() {
    let available = std::thread::available_parallelism().map_or(1, |n| n.get());
    println!(
        "{}",
        json!({
            "kind": "environment",
            "sha": std::env::var("NODES_BENCH_SHA").ok(),
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "available_parallelism": available,
            "trials_per_case": TRIALS,
            "debug_assertions": cfg!(debug_assertions),
        })
    );
    for width in WIDTHS {
        for items in ITEMS {
            let (graph, source, leaves) = fixture(width, items);
            let mut samples: [Vec<Sample>; 4] = std::array::from_fn(|_| Vec::new());
            // Alternate the cap order to limit systematic temperature/order bias.
            // No cached warmup: every recorded evaluation is evaluator-cold.
            for trial in 0..TRIALS {
                for order in 0..CAPS.len() {
                    let index = if trial % 2 == 0 {
                        order
                    } else {
                        CAPS.len() - 1 - order
                    };
                    let cap = CAPS[index];
                    let observed = sample(&graph, source, &leaves, items, cap);
                    println!(
                        "{}",
                        json!({
                            "kind": "sample",
                            "width": width,
                            "items_per_leaf": items,
                            "nodes": width + 1,
                            "leaf_items": width * items,
                            "requested_cap": cap,
                            "trial": trial,
                            "wall_ms": observed.wall_ms,
                            "cpu_ms": observed.cpu_ms,
                            "computed": width + 1,
                            "cached": 0,
                        })
                    );
                    samples[index].push(observed);
                }
            }
            let serial = median(&samples[0]);
            for (index, case) in samples.iter().enumerate() {
                let wall = median(case);
                let sum_wall: f64 = case.iter().map(|s| s.wall_ms).sum();
                let sum_cpu: f64 = case.iter().map(|s| s.cpu_ms).sum();
                let max = case.iter().map(|s| s.wall_ms).fold(0., f64::max);
                let min = case.iter().map(|s| s.wall_ms).fold(f64::INFINITY, f64::min);
                println!(
                    "{}",
                    json!({
                        "kind": "summary",
                        "width": width,
                        "items_per_leaf": items,
                        "requested_cap": CAPS[index],
                        "median_wall_ms": wall,
                        "min_wall_ms": min,
                        "max_wall_ms": max,
                        "speedup_vs_cap_1": serial / wall,
                        "leaf_items_per_second_at_median": (width * items) as f64 * 1000. / wall,
                        "mean_cpu_ms": sum_cpu / case.len() as f64,
                        "effective_cpu_cores": sum_cpu / sum_wall,
                        "cpu_percent_of_available_logical_cpus": 100. * sum_cpu / sum_wall / available as f64,
                    })
                );
            }
        }
    }
}
