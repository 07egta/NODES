//! Bounded, independent Data Tree storage benchmark; no production instrumentation.
use nodes::data_tree as dt;
use nodes::model::{MAX_ITEMS, MAX_TOTAL_WEIGHT, Tree, Value};
use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

const QUERIES: usize = 4096;
const SAMPLES: usize = 21;
const PEAK_LIMIT: usize = 64 * 1024 * 1024;
const CASES: [(usize, usize); 12] = [
    (0, 0),
    (1, 0),
    (1, 16_384),
    (16, 16_384),
    (256, 16_384),
    (4096, 16_384),
    (16_384, 16_384),
    (256, 0),
    (256, 64),
    (256, 1024),
    (256, 4096),
    (16_384, 1),
];

struct Meter;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn added(bytes: usize) {
    let live = LIVE.fetch_add(bytes, Relaxed) + bytes;
    PEAK.fetch_max(live, Relaxed);
}

// SAFETY: all requests and layouts are forwarded unchanged to System. Only
// successful allocations contribute to the requested-byte counters. The
// inherited realloc counts the temporary old + new blocks, not OS RSS.
unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            added(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(ptr, layout) };
    }
}

#[global_allocator]
static ALLOCATOR: Meter = Meter;

fn bounded(branches: usize, items: usize) {
    assert!(branches <= MAX_ITEMS && items <= MAX_ITEMS);
    assert!(branches != 0 || items == 0);
    assert!(3 * branches + items <= MAX_TOTAL_WEIGHT / 2);
}

fn branch_len(branches: usize, items: usize, b: usize) -> usize {
    items / branches + (b < items % branches) as usize
}

fn offset(branches: usize, items: usize, b: usize) -> usize {
    b * (items / branches) + b.min(items % branches)
}

fn build(branches: usize, items: usize) -> Tree {
    bounded(branches, items);
    let mut tree = Tree::default();
    for b in 0..branches {
        let first = offset(branches, items, b);
        let values = (0..branch_len(branches, items, b))
            .map(|i| Value::Number((first + i) as f64))
            .collect();
        tree.branches.insert(vec![7, b as u32], values);
    }
    dt::validate_topology(&tree).expect("bounded fixture");
    tree
}

fn verify(tree: &Tree, branches: usize, items: usize, reversed: bool) {
    assert_eq!(tree.branches.len(), branches);
    assert_eq!(tree.item_count(), items);
    for b in 0..branches {
        let values = dt::branch(tree, &[7, b as u32]).expect("expected path");
        let len = branch_len(branches, items, b);
        assert_eq!(values.len(), len);
        for (i, value) in values.iter().enumerate() {
            let index = if reversed { len - 1 - i } else { i };
            assert_eq!(
                value.number().expect("number").to_bits(),
                ((offset(branches, items, b) + index) as f64).to_bits()
            );
        }
    }
}

struct Query {
    path: [u32; 2],
    index: usize,
    branch_expected: u64,
    item_expected: u64,
}

fn queries(branches: usize, items: usize) -> Vec<Query> {
    (0..QUERIES)
        .map(|q| {
            let missing = branches == 0 || q.is_multiple_of(4);
            let b = if missing {
                branches
            } else {
                (q * 17) % branches
            };
            let len = if missing {
                0
            } else {
                branch_len(branches, items, b)
            };
            let index = if q % 4 == 1 || len == 0 {
                len
            } else {
                (q * 13) % len
            };
            let item_expected = if index < len {
                (offset(branches, items, b) + index + 1) as u64
            } else {
                0
            };
            Query {
                path: [7, b as u32],
                index,
                branch_expected: if missing { 0 } else { len as u64 + 1 },
                item_expected,
            }
        })
        .collect()
}

fn branch_lookup(tree: &Tree, q: &Query) -> u64 {
    dt::branch(tree, black_box(&q.path)).map_or(0, |v| v.len() as u64 + 1)
}

fn item_lookup(tree: &Tree, q: &Query) -> u64 {
    match dt::item(tree, black_box(&q.path), black_box(q.index)) {
        Some(Value::Number(n)) => *n as u64 + 1,
        None => 0,
        Some(_) => panic!("unexpected value type"),
    }
}

struct Sample {
    ns: u128,
    retained: usize,
    peak: usize,
}

fn measure<T>(mut operation: impl FnMut() -> T, verify_result: impl Fn(&T)) -> Vec<Sample> {
    let warm = operation();
    verify_result(&warm);
    drop(warm);
    let mut samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let before = LIVE.load(Relaxed);
        PEAK.store(before, Relaxed);
        let start = Instant::now();
        let output = black_box(operation());
        let ns = start.elapsed().as_nanos();
        let retained = LIVE.load(Relaxed).saturating_sub(before);
        let peak = PEAK.load(Relaxed).saturating_sub(before);
        assert!(
            peak <= PEAK_LIMIT,
            "benchmark peak allocation budget exceeded"
        );
        assert!(retained <= peak);
        verify_result(&output);
        drop(output);
        assert_eq!(
            LIVE.load(Relaxed),
            before,
            "live allocation did not recover"
        );
        samples.push(Sample { ns, retained, peak });
    }
    samples
}

fn report(operation: &str, b: usize, n: usize, queries: usize, samples: &[Sample]) {
    let mut times: Vec<_> = samples.iter().map(|s| s.ns).collect();
    times.sort_unstable();
    let p50 = times[(SAMPLES - 1) / 2];
    let p95 = times[(SAMPLES * 95).div_ceil(100) - 1];
    let max = times[SAMPLES - 1];
    let retained = samples.iter().map(|s| s.retained).max().unwrap();
    let peak = samples.iter().map(|s| s.peak).max().unwrap();
    let raw = samples
        .iter()
        .map(|s| format!("{}:{}:{}", s.ns, s.retained, s.peak))
        .collect::<Vec<_>>()
        .join(";");
    println!("{operation},{b},{n},{queries},{SAMPLES},{p50},{p95},{max},{retained},{peak},{raw}");
}

fn run_case(b: usize, n: usize) {
    report(
        "build_validated",
        b,
        n,
        0,
        &measure(|| build(b, n), |out| verify(out, b, n, false)),
    );
    let tree = build(b, n);
    let qs = queries(b, n);
    // Check each hit and miss, not merely the aggregate checksum.
    for q in &qs {
        assert_eq!(branch_lookup(&tree, q), q.branch_expected);
        assert_eq!(item_lookup(&tree, q), q.item_expected);
    }
    let branch_sum: u64 = qs.iter().map(|q| q.branch_expected).sum();
    let item_sum: u64 = qs.iter().map(|q| q.item_expected).sum();
    let branches = measure(
        || qs.iter().map(|q| branch_lookup(&tree, q)).sum::<u64>(),
        |sum| assert_eq!(*sum, branch_sum),
    );
    let items = measure(
        || qs.iter().map(|q| item_lookup(&tree, q)).sum::<u64>(),
        |sum| assert_eq!(*sum, item_sum),
    );
    assert!(branches.iter().chain(&items).all(|s| s.peak == 0));
    report("branch_lookup_batch", b, n, QUERIES, &branches);
    report("item_lookup_batch", b, n, QUERIES, &items);
    report(
        "clone",
        b,
        n,
        0,
        &measure(|| tree.clone(), |out| verify(out, b, n, false)),
    );
    report(
        "checked_identity",
        b,
        n,
        0,
        &measure(
            || dt::apply_transform(&tree, dt::PortTransform::None).unwrap(),
            |out| verify(out, b, n, false),
        ),
    );
    report(
        "reverse",
        b,
        n,
        0,
        &measure(
            || dt::reverse(&tree).unwrap(),
            |out| verify(out, b, n, true),
        ),
    );
    verify(&tree, b, n, false);
}

fn main() {
    eprintln!(
        "arch={} os={} value_bytes={} max_items={} max_weight={} peak_limit_bytes={}",
        std::env::consts::ARCH,
        std::env::consts::OS,
        std::mem::size_of::<Value>(),
        MAX_ITEMS,
        MAX_TOTAL_WEIGHT,
        PEAK_LIMIT
    );
    println!(
        "operation,branches,items,queries,samples,p50_ns,p95_ns,max_ns,retained_bytes_max,peak_bytes_max,raw_ns_retained_peak"
    );
    for (branches, items) in CASES {
        run_case(branches, items);
    }
}

#[test]
fn fixture_and_lookup_smoke() {
    // The test harness can allocate on other threads. Only the standalone
    // executable measures allocation deltas.
    for (b, n) in [(0, 0), (1, 0), (3, 8), (256, 64), (16_384, 1)] {
        let tree = build(b, n);
        verify(&tree, b, n, false);
        for q in queries(b, n) {
            assert_eq!(branch_lookup(&tree, &q), q.branch_expected);
            assert_eq!(item_lookup(&tree, &q), q.item_expected);
        }
        verify(&tree.clone(), b, n, false);
        verify(
            &dt::apply_transform(&tree, dt::PortTransform::None).unwrap(),
            b,
            n,
            false,
        );
        verify(&dt::reverse(&tree).unwrap(), b, n, true);
    }
}
