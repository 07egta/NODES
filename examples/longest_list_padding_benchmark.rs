//! Manual release comparison for the actual Longest-only SetMatchLength adapter.
use nodes::gh_sets::run_list;
use nodes::model::{MAX_ITEMS, NodeKind, Value};
use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

static COUNT: AtomicBool = AtomicBool::new(false);
static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static REALLOCS: AtomicUsize = AtomicUsize::new(0);
static BYTES: AtomicUsize = AtomicUsize::new(0);

struct Counting;

fn record(counter: &AtomicUsize, bytes: usize) {
    if COUNT.load(Ordering::Relaxed) {
        counter.fetch_add(1, Ordering::Relaxed);
        BYTES.fetch_add(bytes, Ordering::Relaxed);
    }
}

// SAFETY: Forward the original allocator arguments to System unchanged;
// bookkeeping only uses atomics and never allocates.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record(&ALLOCS, layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record(&ALLOCS, layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        record(&REALLOCS, size);
        unsafe { System.realloc(ptr, layout, size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

// The original longest output construction from the pinned base. Inputs here
// are prevalidated, so adapter dispatch/setting validation is not included.
fn legacy(first: &[Value], other: &[Value]) -> Vec<Value> {
    let target = first.len().max(other.len());
    assert!(target <= MAX_ITEMS);
    if first.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<Value> = first.iter().take(target).cloned().collect();
    if let Some(last) = first.last() {
        while out.len() < target {
            out.push(last.clone());
        }
    }
    out
}

fn current(first: &[Value], other: &[Value]) -> Vec<Value> {
    run_list(
        NodeKind::SetMatchLength,
        &[first, other, &[Value::Number(0.)]],
        &|| false,
    )
    .unwrap()
}

type Padding = fn(&[Value], &[Value]) -> Vec<Value>;

fn allocations(f: Padding, first: &[Value], other: &[Value]) -> (usize, usize, usize) {
    ALLOCS.store(0, Ordering::Relaxed);
    REALLOCS.store(0, Ordering::Relaxed);
    BYTES.store(0, Ordering::Relaxed);
    COUNT.store(true, Ordering::Relaxed);
    let result = f(black_box(first), black_box(other));
    black_box(&result);
    COUNT.store(false, Ordering::Relaxed);
    (
        ALLOCS.load(Ordering::Relaxed),
        REALLOCS.load(Ordering::Relaxed),
        BYTES.load(Ordering::Relaxed),
    )
}

fn elapsed(f: Padding, first: &[Value], other: &[Value], iterations: usize) -> u128 {
    let start = Instant::now();
    for _ in 0..iterations {
        black_box(f(black_box(first), black_box(other)));
    }
    start.elapsed().as_nanos()
}

fn main() {
    for (n, m) in [
        (1, 8),
        (1, MAX_ITEMS),
        (2, MAX_ITEMS - 1),
        (MAX_ITEMS / 2 + 1, MAX_ITEMS),
        (4096, 4096),
        (MAX_ITEMS, 1),
    ] {
        let first: Vec<_> = (0..n).map(|i| Value::Number(i as f64)).collect();
        let other = vec![Value::Number(99.); m];
        assert_eq!(legacy(&first, &other), current(&first, &other));
        let old_alloc = allocations(legacy, &first, &other);
        let new_alloc = allocations(current, &first, &other);
        let iterations = (1_000_000 / n.max(m)).max(16);
        let mut old = [0; 9];
        let mut new = [0; 9];
        for i in 0..old.len() {
            if i % 2 == 0 {
                old[i] = elapsed(legacy, &first, &other, iterations);
                new[i] = elapsed(current, &first, &other, iterations);
            } else {
                new[i] = elapsed(current, &first, &other, iterations);
                old[i] = elapsed(legacy, &first, &other, iterations);
            }
        }
        old.sort_unstable();
        new.sort_unstable();
        println!(
            "first={n} other={m} old_alloc={old_alloc:?} current_alloc={new_alloc:?} \
             iterations={iterations} old_median_ns={} current_median_ns={}",
            old[4], new[4]
        );
    }
}
