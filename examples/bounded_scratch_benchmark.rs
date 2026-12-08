//! Same-source, same-host baseline/head fixture; allocation instrumentation is
//! deliberately confined to this executable, not the application allocator.
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::polygon_triangulation::triangulate;
use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static CALLS: AtomicUsize = AtomicUsize::new(0);

fn added(bytes: usize) {
    let live = LIVE.fetch_add(bytes, Relaxed) + bytes;
    PEAK.fetch_max(live, Relaxed);
}

// SAFETY: forward the unchanged pointer/layout contract to System. Bookkeeping
// uses nonallocating atomics only; account for successful allocations/reallocs
// and subtract the original layout only when ownership has been released.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            CALLS.fetch_add(1, Relaxed);
            added(layout.size());
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            CALLS.fetch_add(1, Relaxed);
            added(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let next = unsafe { System.realloc(ptr, layout, new_size) };
        if !next.is_null() {
            CALLS.fetch_add(1, Relaxed);
            LIVE.fetch_sub(layout.size(), Relaxed);
            added(new_size);
        }
        next
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn graph_case(mode: &str) -> (Graph, u64, u64, Tree) {
    let (branches, width) = match mode {
        "dense" => (64, 128),
        "sparse" => (8192, 1),
        "repeat" => (256, 32),
        _ => panic!("unknown graph workload"),
    };
    let input = Tree {
        branches: (0..branches)
            .map(|branch| {
                let values = if branch % 7 == 0 {
                    Vec::new()
                } else {
                    (0..width)
                        .map(|i| {
                            Value::Number(if mode == "repeat" { 5. } else { f64::from(i) })
                        })
                        .collect()
                };
                (vec![7, branch * 2], values)
            })
            .collect(),
    };
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph.bake_node(source, &input).unwrap();
    let add = graph.add(NodeKind::Add, [0., 0.]).unwrap();
    graph.connect(source, add, "a").unwrap();
    if mode == "repeat" {
        graph
            .node_mut(add)
            .unwrap()
            .params
            .insert(nodes::data_tree::MATCH_PARAM.into(), 0.);
    }
    let simplify = graph.add(NodeKind::SimplifyTree, [0., 0.]).unwrap();
    graph.connect(add, simplify, "tree").unwrap();
    let stats = graph.add(NodeKind::TreeStatistics, [0., 0.]).unwrap();
    graph.connect(simplify, stats, "tree").unwrap();
    (graph, add, stats, input)
}

fn verify(result: &nodes::engine::Evaluation, add: u64, stats: u64, input: &Tree, offset: f64) {
    assert!(!result.cancelled);
    let added = result.outputs[&add].as_ref().unwrap();
    let counts = result.outputs[&stats].as_ref().unwrap();
    assert_eq!(added.branches.len(), input.branches.len());
    assert_eq!(counts.branches.len(), input.branches.len());
    for (path, values) in &input.branches {
        let actual = &added.branches[path];
        assert_eq!(actual.len(), values.len());
        for (a, b) in actual.iter().zip(values) {
            assert_eq!(
                a.number().unwrap().to_bits(),
                (b.number().unwrap() + offset).to_bits()
            );
        }
        assert_eq!(
            counts.branches.get(&path[1..]).unwrap(),
            &[Value::Number(values.len() as f64)]
        );
    }
}

fn measure(mode: &str, items: usize, run: impl FnOnce()) {
    let baseline = LIVE.load(Relaxed);
    let calls = CALLS.load(Relaxed);
    PEAK.store(baseline, Relaxed);
    let start = Instant::now();
    run();
    let elapsed = start.elapsed().as_nanos();
    let allocations = CALLS.load(Relaxed) - calls;
    let peak = PEAK.load(Relaxed);
    let live_after = LIVE.load(Relaxed);
    println!(
        "{{\"workload\":\"{mode}\",\"items\":{items},\"elapsed_ns\":{elapsed},\"alloc_realloc_calls\":{allocations},\"peak_requested_heap_bytes\":{peak},\"initial_requested_heap_bytes\":{baseline},\"final_requested_heap_bytes\":{live_after}}}"
    );
}

fn graph_bench(mode: &str) {
    let (mut graph, add, stats, input) = graph_case(mode);
    let mut evaluator = Evaluator::default();
    evaluator.set_max_threads(1);
    graph.node_mut(add).unwrap().params.insert("b".into(), 1.);
    verify(
        &evaluator.evaluate(&graph, &|| false),
        add,
        stats,
        &input,
        1.,
    );
    measure(mode, input.item_count(), || {
        for offset in [2., 3., 4., 5.] {
            graph
                .node_mut(add)
                .unwrap()
                .params
                .insert("b".into(), offset);
            let result = evaluator.evaluate(black_box(&graph), &|| false);
            verify(&result, add, stats, &input, offset);
            black_box(result);
        }
    });
}

fn polygon_bench() {
    let polygon = |n: usize| -> Vec<[f64; 3]> {
        (0..n)
            .map(|i| {
                let a = std::f64::consts::TAU * i as f64 / n as f64;
                [a.cos(), a.sin(), 0.]
            })
            .collect()
    };
    let small = polygon(4);
    let medium = polygon(32);
    let check = |points: &[[f64; 3]]| {
        let result = triangulate(black_box(points), &|| false).unwrap();
        let n = points.len();
        assert_eq!(result.len(), n - 2);
        for (i, triangle) in result.iter().enumerate() {
            let expected = if i + 1 == n - 2 {
                [n - 3, n - 2, n - 1]
            } else {
                [n - 1, i, i + 1]
            };
            assert_eq!(*triangle, expected);
        }
        black_box(result);
    };
    check(&medium);
    measure("polygon", 36_000, || {
        for _ in 0..1000 {
            check(&small);
            check(&medium);
        }
    });
}

fn main() {
    let mode = std::env::args()
        .nth(1)
        .expect("dense|sparse|repeat|polygon");
    if mode == "polygon" {
        polygon_bench();
    } else {
        graph_bench(&mode);
    }
}
