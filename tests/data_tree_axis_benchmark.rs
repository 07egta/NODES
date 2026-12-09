//! Independent scalar Data Tree axis benchmark; production code is unchanged.
//! cargo test --release --locked --test data_tree_axis_benchmark -- --nocapture --test-threads=1
//! Also runs in the existing all-targets Check (development/test profile).
use nodes::data_tree as dt;
use nodes::data_tree_nodes::run_list;
use nodes::model::{MAX_ITEMS, MAX_TOTAL_WEIGHT, NodeKind, Tree, Value};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::io::{self, Write};
use std::time::Instant;

const SAMPLES: usize = 9;
const WARMUP: usize = 2;
const PROBES: usize = 4096;
const MAX_BENCH_HEAP: i64 = 64 * 1024 * 1024;

// Total item count, not items per branch, is the second independent axis.
// The shared (64, 8192) case appears only once.
const CASES: &[(usize, usize)] = &[
    (64, 0),
    (64, 64),
    (64, 1024),
    (64, 4096),
    (64, 8192),
    (64, 16384),
    (1, 8192),
    (16, 8192),
    (256, 8192),
    (1024, 8192),
    (8192, 8192),
    (16384, 8192),
    (16384, 0),
    (1, 16384),
];

#[derive(Clone, Copy, Default)]
struct Stats {
    live: i64,
    peak: i64,
    requested: usize,
    calls: usize,
}

thread_local! {
    // Const TLS has no allocating initialization. Scope is the measuring
    // thread, not the test harness or another worker.
    static TRACK: Cell<Option<Stats>> = const { Cell::new(None) };
}

fn record(added: usize, removed: usize, allocation: bool) {
    // Allocator bookkeeping must never allocate or unwind. Ignore other threads
    // and accesses after TLS destruction. All benchmarked APIs are synchronous.
    let _ = TRACK.try_with(|cell| {
        if let Some(mut stats) = cell.get() {
            stats.live = stats
                .live
                .saturating_add(added as i64)
                .saturating_sub(removed as i64);
            stats.peak = stats.peak.max(stats.live);
            if allocation {
                stats.calls = stats.calls.saturating_add(1);
                stats.requested = stats.requested.saturating_add(added);
            }
            cell.set(Some(stats));
        }
    });
}

struct CountingAllocator;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

// SAFETY: all pointer/layout operations are forwarded to System unchanged.
// Counters record only successful allocations; failed realloc preserves the
// old allocation. Bookkeeping never dereferences or modifies returned memory.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            record(layout.size(), 0, true);
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            record(layout.size(), 0, true);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        record(0, layout.size(), false);
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let next = unsafe { System.realloc(ptr, layout, size) };
        if !next.is_null() {
            record(size, layout.size(), true);
        }
        next
    }
}

// Deterministic balanced distribution, including explicit empty branches
// whenever items < branches. Path depth and scalar value type stay fixed.
fn span(branches: usize, items: usize, b: usize) -> (usize, usize) {
    let width = items / branches;
    let extra = items % branches;
    (b * width + b.min(extra), width + usize::from(b < extra))
}

fn build(branches: usize, items: usize) -> Tree {
    Tree {
        branches: (0..branches)
            .map(|b| {
                let (start, len) = span(branches, items, b);
                let values = (start..start + len)
                    .map(|i| Value::Number(i as f64))
                    .collect();
                (vec![7, b as u32], values)
            })
            .collect(),
    }
}

fn verify_tree(tree: &Tree, branches: usize, items: usize, copies: usize) {
    dt::validate_topology(tree).expect("valid output");
    assert_eq!(tree.branches.len(), branches);
    assert_eq!(tree.item_count(), items * copies);
    assert_eq!(tree.weight(), items * copies + 3 * branches);
    for b in 0..branches {
        let (start, len) = span(branches, items, b);
        let list = dt::branch(tree, &[7, b as u32]).expect("branch preserved");
        assert_eq!(list.len(), len * copies);
        for (i, value) in list.iter().enumerate() {
            assert_eq!(*value, Value::Number((start + i % len) as f64));
        }
    }
}

type ProbeResult = (usize, usize, usize, u64);

fn lookup(tree: &Tree, branches: usize) -> ProbeResult {
    let mut lengths = 0;
    let mut hits = 0;
    let mut misses = 0;
    let mut checksum = 0;
    for i in 0..PROBES {
        let b = (i * 4051) % branches;
        let path = [7, b as u32];
        let list = dt::branch(black_box(tree), black_box(&path)).expect("present branch");
        let len = list.len();
        lengths += len;
        if let Some(value) = dt::item(tree, black_box(&path), black_box(len.saturating_sub(1))) {
            hits += 1;
            checksum += value.number().expect("scalar item") as u64 + 1;
        }
        misses += usize::from(dt::item(tree, black_box(&path), black_box(len)).is_none());
        misses += usize::from(dt::branch(tree, black_box(&[8, b as u32])).is_none());
    }
    (lengths, hits, misses, checksum)
}

fn expected_lookup(branches: usize, items: usize) -> ProbeResult {
    let mut lengths = 0;
    let mut hits = 0;
    let mut checksum = 0;
    for i in 0..PROBES {
        let (start, len) = span(branches, items, (i * 4051) % branches);
        lengths += len;
        if len != 0 {
            hits += 1;
            checksum += (start + len) as u64;
        }
    }
    (lengths, hits, PROBES * 2, checksum)
}

// Invoke actual existing branch-local node API, rather than duplicating the
// production repeat algorithm. Path assembly is included in the measurement;
// evaluator scheduling/matching is deliberately not included.
fn duplicate(tree: &Tree, kind: NodeKind) -> Tree {
    assert!(tree.item_count() <= MAX_ITEMS / 2);
    let mut remaining = MAX_ITEMS;
    let mut weight = MAX_TOTAL_WEIGHT / 2 - tree.branches.len() * 3;
    let mut output = Tree::default();
    for (path, values) in &tree.branches {
        let count = if kind == NodeKind::DuplicateData {
            2
        } else {
            values.len() * 2
        };
        let setting = [Value::Number(count as f64)];
        let copied = run_list(
            kind,
            &[values.as_slice(), &setting],
            remaining,
            weight,
            &|| false,
        )
        .expect("bounded duplication");
        remaining -= copied.len();
        weight -= copied.len(); // all fixture values have logical weight 1
        output.branches.insert(path.clone(), copied);
    }
    output
}

fn memory_sample<T>(work: impl FnOnce() -> T) -> (T, Stats) {
    TRACK.with(|cell| cell.set(Some(Stats::default())));
    let result = black_box(work());
    let stats = TRACK.with(|cell| cell.take().expect("active measurement"));
    (result, stats)
}

fn measure<T>(
    out: &mut impl Write,
    case: (usize, usize),
    operation: &str,
    work: impl Fn() -> T,
    verify: impl Fn(&T),
) {
    for _ in 0..WARMUP {
        verify(&black_box(work()));
    }
    let mut raw = [0; SAMPLES];
    for time in &mut raw {
        let start = Instant::now();
        let result = black_box(work());
        *time = start.elapsed().as_nanos();
        verify(&result); // verification and result destruction are untimed
    }
    let (result, stats) = memory_sample(work);
    verify(&result);
    assert!(stats.live >= 0 && stats.peak >= stats.live);
    assert!(stats.peak <= MAX_BENCH_HEAP);
    let mut sorted = raw;
    sorted.sort_unstable();
    writeln!(
        out,
        "branches={} items={} op={} min_ns={} p50_ns={} max_ns={} \
         retained_bytes={} peak_live_delta_bytes={} requested_bytes={} \
         allocation_calls={} raw_ns={raw:?}",
        case.0,
        case.1,
        operation,
        sorted[0],
        sorted[SAMPLES / 2],
        sorted[SAMPLES - 1],
        stats.live,
        stats.peak,
        stats.requested,
        stats.calls,
    )
    .expect("write benchmark row");
}

#[test]
fn bounded_independent_branch_and_item_axes() {
    // Known allocation sanity check outside the timings.
    let (buffer, stats) = memory_sample(|| vec![0u8; 4096]);
    assert_eq!(buffer.len(), 4096);
    assert_eq!(stats.live, 4096);
    assert_eq!(stats.peak, 4096);
    drop(buffer);

    // Direct stdout records rows in existing CI even when libtest captures
    // println! output. Keep formatting/printing outside measured intervals.
    let mut out = io::stdout().lock();
    writeln!(
        out,
        "data_tree_axis_v1 os={} arch={} debug_assertions={} samples={} warmup={} \
         lookup_iterations={} value_size={} max_items={} max_weight={} checkout={}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        cfg!(debug_assertions),
        SAMPLES,
        WARMUP,
        PROBES,
        std::mem::size_of::<Value>(),
        MAX_ITEMS,
        MAX_TOTAL_WEIGHT,
        std::env::var("GITHUB_SHA").unwrap_or_else(|_| "local-unrecorded".into()),
    )
    .expect("write benchmark header");

    for &(branches, items) in CASES {
        assert!((1..=MAX_ITEMS).contains(&branches) && items <= MAX_ITEMS);
        assert!(items + 3 * branches <= MAX_TOTAL_WEIGHT / 2);
        let case = (branches, items);
        measure(
            &mut out,
            case,
            "build",
            || build(branches, items),
            |tree| verify_tree(tree, branches, items, 1),
        );
        let tree = build(branches, items);
        let expected = expected_lookup(branches, items);
        measure(
            &mut out,
            case,
            "lookup_batch",
            || lookup(black_box(&tree), branches),
            |result| assert_eq!(*result, expected),
        );
        measure(
            &mut out,
            case,
            "clone",
            || black_box(&tree).clone(),
            |result| verify_tree(result, branches, items, 1),
        );
        if items <= MAX_ITEMS / 2 {
            for (kind, name) in [
                (NodeKind::DuplicateData, "duplicate_x2"),
                (NodeKind::RepeatData, "repeat_to_2n"),
            ] {
                measure(
                    &mut out,
                    case,
                    name,
                    || duplicate(black_box(&tree), kind),
                    |result| verify_tree(result, branches, items, 2),
                );
            }
        } else {
            writeln!(
                out,
                "branches={branches} items={items} op=duplicate_x2 status=skipped_item_cap"
            )
            .expect("write skip");
            writeln!(
                out,
                "branches={branches} items={items} op=repeat_to_2n status=skipped_item_cap"
            )
            .expect("write skip");
        }
        verify_tree(&tree, branches, items, 1);
    }
}
