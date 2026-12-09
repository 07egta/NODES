//! Cold, two-level legacy evaluator fan-out benchmark. No product instrumentation.
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, MAX_TOTAL_WEIGHT, NodeId, NodeKind, Value};
use serde::Serialize;
use serde_json::json;
use std::time::{Duration, Instant};

const WIDTHS: [usize; 7] = [1, 6, 7, 8, 64, 256, 1024];
const ITEMS: [usize; 3] = [1, 128, 512];
const CAPS: [Option<usize>; 5] = [Some(1), Some(2), Some(4), Some(8), None];
const TRIALS: usize = 7;

// Process CPU time (all threads, user + kernel), not thread wall time.
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
fn cpu_time() -> Duration {
    use std::ffi::{c_int, c_long};

    #[repr(C)]
    struct Timespec {
        sec: c_long,
        nsec: c_long,
    }

    unsafe extern "C" {
        fn clock_gettime(clock_id: c_int, time: *mut Timespec) -> c_int;
    }

    // Linux CLOCK_PROCESS_CPUTIME_ID; 64-bit Linux timespec ABI.
    let mut time = Timespec { sec: 0, nsec: 0 };
    // SAFETY: time is writable and has the native layout; no pointer is retained.
    let result = unsafe { clock_gettime(2, &mut time) };
    assert_eq!(result, 0, "{}", std::io::Error::last_os_error());
    assert!(time.sec >= 0 && (0..1_000_000_000).contains(&time.nsec));
    Duration::new(time.sec as u64, time.nsec as u32)
}

#[cfg(target_os = "windows")]
fn cpu_time() -> Duration {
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

    let mut creation = FileTime::default();
    let mut exit = FileTime::default();
    let mut kernel = FileTime::default();
    let mut user = FileTime::default();
    // SAFETY: the current-process pseudo handle is valid without closing, and
    // all four non-overlapping output pointers reference writable FILETIMEs.
    let result = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    assert_ne!(result, 0, "{}", std::io::Error::last_os_error());
    let ticks = kernel.ticks().checked_add(user.ticks()).unwrap();
    // FILETIME units are 100 ns, not a promise of accounting resolution.
    Duration::new(ticks / 10_000_000, ((ticks % 10_000_000) * 100) as u32)
}

#[cfg(not(any(
    target_os = "windows",
    all(target_os = "linux", target_pointer_width = "64")
)))]
fn cpu_time() -> Duration {
    panic!("process CPU clock is supported on Windows and 64-bit Linux only");
}

fn fixture(width: usize, items: usize) -> (Graph, NodeId, Vec<NodeId>) {
    let mut graph = Graph::default();
    let root = graph.add(NodeKind::Series, [0., 0.]).unwrap();
    graph.node_mut(root).unwrap().params.extend([
        ("start".into(), 3.),
        ("step".into(), 2.),
        ("count".into(), items as f64),
    ]);
    let mut sinks = Vec::with_capacity(width);
    for index in 0..width {
        let sink = graph.add(NodeKind::Add, [0., 0.]).unwrap();
        let node = graph.node_mut(sink).unwrap();
        node.params.insert("b".into(), (index + 1) as f64);
        // Build the fixture outside the timer, then validate the entire graph.
        // Each sink has exactly one authored wire, from the same source.
        node.inputs.insert("a".into(), root);
        sinks.push(sink);
    }
    graph.validate().unwrap();
    assert_eq!(graph.nodes.len(), width + 1);
    assert!((width + 1) * (items + 2) < MAX_TOTAL_WEIGHT);
    (graph, root, sinks)
}

fn verify_tree(evaluation: &Evaluation, id: NodeId, items: usize, offset: usize) {
    let tree = evaluation.outputs[&id].as_ref().unwrap();
    assert_eq!(tree.branches.len(), 1);
    let values = &tree.branches[&vec![0]];
    assert_eq!(values.len(), items);
    for (index, value) in values.iter().enumerate() {
        let expected = (3 + 2 * index + offset) as f64;
        assert_eq!(*value, Value::Number(expected), "node {id}, item {index}");
    }
}

#[derive(Serialize)]
struct Sample {
    trial: usize,
    wall_ms: f64,
    engine_ms: f64,
    cpu_ms: f64,
    computed: usize,
    cached: usize,
}

fn measure(
    graph: &Graph,
    root: NodeId,
    sinks: &[NodeId],
    items: usize,
    cap: Option<usize>,
    trial: usize,
) -> Sample {
    // Fresh evaluator on every trial. Graph construction, assertions and drop
    // are deliberately outside the timed interval. Never warm the same cache.
    let mut evaluator = Evaluator::default();
    if let Some(threads) = cap {
        evaluator.set_max_threads(threads);
    }
    let cpu_before = cpu_time();
    let start = Instant::now();
    let evaluation = evaluator.evaluate(graph, &|| false);
    let wall_ms = start.elapsed().as_secs_f64() * 1000.;
    let cpu_ms = cpu_time()
        .checked_sub(cpu_before)
        .expect("process CPU clock went backwards")
        .as_secs_f64()
        * 1000.;
    assert!(wall_ms > 0.);
    assert!(!evaluation.cancelled);
    assert_eq!(
        (evaluation.computed, evaluation.cached),
        (sinks.len() + 1, 0)
    );
    assert_eq!(evaluation.outputs.len(), sinks.len() + 1);
    assert_eq!(evaluation.node_timings.len(), sinks.len() + 1);
    assert!(evaluation.node_timings.values().all(|timing| !timing.cached));
    verify_tree(&evaluation, root, items, 0);
    for (index, &id) in sinks.iter().enumerate() {
        verify_tree(&evaluation, id, items, index + 1);
    }
    Sample {
        trial,
        wall_ms,
        engine_ms: evaluation.elapsed_ms,
        cpu_ms,
        computed: evaluation.computed,
        cached: evaluation.cached,
    }
}

fn median_wall(samples: &[Sample]) -> f64 {
    let mut times: Vec<_> = samples.iter().map(|sample| sample.wall_ms).collect();
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

fn run() -> serde_json::Value {
    let available = std::thread::available_parallelism()
        .ok()
        .map(|n| n.get());
    let mut rows = Vec::new();
    for items in ITEMS {
        for width in WIDTHS {
            let (graph, root, sinks) = fixture(width, items);
            let mut samples: [Vec<Sample>; CAPS.len()] = std::array::from_fn(|_| Vec::new());
            // One unrecorded cold evaluation per cap to warm code/allocator,
            // not the evaluator cache. Rotate and reverse cap order by trial.
            for cap in CAPS {
                let _ = measure(&graph, root, &sinks, items, cap, 0);
            }
            for trial in 0..TRIALS {
                for index in 0..CAPS.len() {
                    let step = if trial & 1 == 0 {
                        index
                    } else {
                        CAPS.len() - 1 - index
                    };
                    let slot = (step + trial) % CAPS.len();
                    samples[slot].push(measure(&graph, root, &sinks, items, CAPS[slot], trial));
                }
            }
            let serial_median = median_wall(&samples[0]);
            for (cap, samples) in CAPS.into_iter().zip(samples) {
                let median = median_wall(&samples);
                let wall_sum: f64 = samples.iter().map(|sample| sample.wall_ms).sum();
                let cpu_sum: f64 = samples.iter().map(|sample| sample.cpu_ms).sum();
                let branch_items = width * items;
                rows.push(json!({
                    "branches": width,
                    "nodes": width + 1,
                    "edges": width,
                    "items_per_branch": items,
                    "branch_output_items": branch_items,
                    "thread_cap": cap,
                    "median_wall_ms": median,
                    "min_wall_ms": samples.iter().map(|s| s.wall_ms).fold(f64::INFINITY, f64::min),
                    "max_wall_ms": samples.iter().map(|s| s.wall_ms).fold(0.0, f64::max),
                    "speedup_vs_cap_1": serial_median / median,
                    "branch_items_per_second": branch_items as f64 * 1000. / median,
                    "sum_wall_ms": wall_sum,
                    "sum_cpu_ms": cpu_sum,
                    "cpu_equivalent_cores": cpu_sum / wall_sum,
                    "cpu_percent_one_core_basis": 100. * cpu_sum / wall_sum,
                    "cpu_percent_available_basis": available.map(|n| 100. * cpu_sum / wall_sum / n as f64),
                    "samples": samples
                }));
            }
        }
    }
    json!({
        "status": "MEASURED",
        "schema_version": 1,
        "source_sha": std::env::var("NODES_BENCH_SHA").ok(),
        "profile_label": std::env::var("NODES_BENCH_PROFILE").ok(),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "debug_assertions": cfg!(debug_assertions),
        "available_parallelism": available,
        "trials_per_row": TRIALS,
        "rows": rows
    })
}

fn main() {
    let report = run();
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}
