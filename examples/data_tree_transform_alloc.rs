//! Paired benchmark of the exact pre-change transform bodies and current APIs.
//! Run alone: cargo run --release --locked --example data_tree_transform_alloc
//! Allocation requests are measured separately from timings; this is not RSS.
use nodes::data_tree::{self, validate_path, validate_topology};
use nodes::model::{MAX_ITEMS, MAX_TOTAL_WEIGHT, Tree, Value};
use std::alloc::{GlobalAlloc, Layout, System};
use std::fmt::Debug;
use std::hint::black_box;
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

const SAMPLES: usize = 9;

static TRACK: AtomicBool = AtomicBool::new(false);
static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static REALLOCS: AtomicUsize = AtomicUsize::new(0);
static REQUESTED: AtomicUsize = AtomicUsize::new(0);

struct CountingAllocator;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn record(counter: &AtomicUsize, bytes: usize) {
    if TRACK.load(Relaxed) {
        counter.fetch_add(1, Relaxed);
        REQUESTED.fetch_add(bytes, Relaxed);
    }
}

// SAFETY: every allocation operation delegates unchanged to System. Counters
// use non-allocating atomics and never access the returned storage.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller supplies a valid layout under GlobalAlloc.
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            record(&ALLOCS, layout.size());
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller supplies a valid layout under GlobalAlloc.
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            record(&ALLOCS, layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the caller supplies the pointer and original System layout.
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: the caller supplies the valid original allocation and size.
        let ptr = unsafe { System.realloc(ptr, layout, size) };
        if !ptr.is_null() {
            record(&REALLOCS, size);
        }
        ptr
    }
}

// Frozen from main 1daf5712ac431d53aad5bdc8fa8db1e64cde10f5.
// Only names/visibility changed; validation and payload weights are shared
// with the current implementation (untouched by this PR).
#[derive(Default)]
struct LegacyBuilder {
    tree: Tree,
    items: usize,
    weight: usize,
}
impl LegacyBuilder {
    fn append(&mut self, path: &[u32], items: &[Value]) -> Result<(), String> {
        validate_path(path)?;
        let new = !self.tree.branches.contains_key(path);
        if new && self.tree.branches.len() >= MAX_ITEMS {
            return Err("枝数の上限を超えました。".into());
        }
        let count = self
            .items
            .checked_add(items.len())
            .ok_or("要素数のオーバーフロー")?;
        let mut weight = self.weight;
        if new {
            weight = weight.saturating_add(path.len() + 1);
        }
        for item in items {
            weight = weight.saturating_add(item.weight());
        }
        if count > MAX_ITEMS || weight > MAX_TOTAL_WEIGHT / 2 {
            return Err("データツリーが容量の上限を超えました。".into());
        }
        // Allocate an owned path only when the branch is first inserted.
        if let Some(branch) = self.tree.branches.get_mut(path) {
            branch.extend_from_slice(items);
        } else {
            self.tree.branches.insert(path.to_vec(), items.to_vec());
        }
        self.items = count;
        self.weight = weight;
        Ok(())
    }
    fn finish(self) -> Tree {
        self.tree
    }
}

fn legacy_graft(tree: &Tree) -> Result<Tree, String> {
    validate_topology(tree)?;
    let mut b = LegacyBuilder::default();
    for (path, values) in &tree.branches {
        // NODES deliberately retains explicit empty branches.
        if values.is_empty() {
            b.append(path, &[])?;
        }
        for (i, value) in values.iter().enumerate() {
            let mut p = path.clone();
            p.push(u32::try_from(i).map_err(|_| "枝番号が大きすぎます。")?);
            // Mixed-depth paths can collide: append, never overwrite.
            b.append(&p, std::slice::from_ref(value))?;
        }
    }
    Ok(b.finish())
}

fn legacy_entwine(trees: &[Tree]) -> Result<Tree, String> {
    let mut b = LegacyBuilder::default();
    for (i, t) in trees.iter().enumerate() {
        validate_topology(t)?;
        let prefix = u32::try_from(i).map_err(|_| "入力数が多すぎます。")?;
        for (p, v) in &t.branches {
            let mut path = vec![prefix];
            path.extend_from_slice(p);
            b.append(&path, v)?;
        }
    }
    Ok(b.finish())
}

fn legacy_partition(tree: &Tree, size: usize) -> Result<Tree, String> {
    validate_topology(tree)?;
    if size == 0 {
        return Err("分割サイズは 1 以上です。".into());
    }
    let mut b = LegacyBuilder::default();
    for (p, v) in &tree.branches {
        if v.is_empty() {
            b.append(p, &[])?;
            continue;
        }
        // At most MAX_ITEMS chunks and MAX_ITEMS existing branch keys
        // can advance this counter, well within the valid path-index range.
        let mut index = 0u32;
        let mut path = p.clone();
        path.push(0);
        let last = p.len();
        for chunk in v.chunks(size) {
            while tree.branches.get(&path).is_some_and(Vec::is_empty) {
                index += 1;
                path[last] = index;
            }
            b.append(&path, chunk)?;
            index += 1;
            path[last] = index;
        }
    }
    Ok(b.finish())
}

fn legacy_dispatch(list: &[Value], pattern: &[bool]) -> Result<(Vec<Value>, Vec<Value>), String> {
    if pattern.is_empty() {
        return Err("パターンが空です。".into());
    }
    if list.len() > MAX_ITEMS {
        return Err("リストが長すぎます。".into());
    }
    let weight = list
        .iter()
        .fold(0usize, |sum, value| sum.saturating_add(value.weight()));
    if weight > MAX_TOTAL_WEIGHT / 2 {
        return Err("リストの容量が上限を超えました。".into());
    }
    let (mut yes, mut no) = (Vec::new(), Vec::new());
    for (i, v) in list.iter().enumerate() {
        if pattern[i % pattern.len()] {
            yes.push(v.clone());
        } else {
            no.push(v.clone());
        }
    }
    Ok((yes, no))
}

fn allocation_stats<T>(f: &impl Fn() -> T) -> (usize, usize, usize) {
    ALLOCS.store(0, Relaxed);
    REALLOCS.store(0, Relaxed);
    REQUESTED.store(0, Relaxed);
    TRACK.store(true, Relaxed);
    let output = black_box(f());
    TRACK.store(false, Relaxed);
    let stats = (
        ALLOCS.load(Relaxed),
        REALLOCS.load(Relaxed),
        REQUESTED.load(Relaxed),
    );
    drop(output);
    stats
}

fn elapsed<T>(f: &impl Fn() -> T) -> Duration {
    let start = Instant::now();
    let output = black_box(f());
    let duration = start.elapsed();
    drop(output);
    duration
}

fn paired<T: PartialEq + Debug>(
    operation: &str,
    items: usize,
    before: impl Fn() -> T,
    after: impl Fn() -> T,
) {
    // Verify full branch maps / value sequences and warm both paths.
    assert_eq!(before(), after());
    let mut old = [Duration::ZERO; SAMPLES];
    let mut new = [Duration::ZERO; SAMPLES];
    for i in 0..SAMPLES {
        if i % 2 == 0 {
            old[i] = elapsed(&before);
            new[i] = elapsed(&after);
        } else {
            new[i] = elapsed(&after);
            old[i] = elapsed(&before);
        }
    }
    old.sort_unstable();
    new.sort_unstable();
    let old_stats = allocation_stats(&before);
    let new_stats = allocation_stats(&after);
    for (variant, samples, (allocs, reallocs, bytes)) in [
        ("baseline", old, old_stats),
        ("current", new, new_stats),
    ] {
        // Direct stdout keeps comparison rows visible under cargo test's
        // output capture. The standalone release run is the primary measure.
        writeln!(
            io::stdout().lock(),
            "{operation},{items},{variant},{},{},{allocs},{reallocs},{bytes}",
            samples[SAMPLES / 2].as_nanos(),
            samples[SAMPLES - 1].as_nanos(),
        )
        .unwrap();
    }
}

fn fixture(items: usize) -> Tree {
    Tree {
        branches: (0..items)
            .step_by(32)
            .map(|start| {
                let path = vec![7, 8, 9, (start / 32) as u32];
                let values = (start..(start + 32).min(items))
                    .map(|i| Value::Number(i as f64))
                    .collect();
                (path, values)
            })
            .collect(),
    }
}

fn main() {
    writeln!(
        io::stdout().lock(),
        "operation,items,variant,p50_ns,max_ns,alloc_calls,realloc_calls,requested_heap_bytes"
    )
    .unwrap();
    for items in [100, 1_000, 10_000, MAX_ITEMS] {
        let tree = fixture(items);
        let trees = std::slice::from_ref(&tree);
        let list: Vec<_> = tree.branches.values().flatten().cloned().collect();
        let pattern = [true, false, true, false, false];
        paired(
            "graft",
            items,
            || legacy_graft(black_box(&tree)).unwrap(),
            || data_tree::graft(black_box(&tree)).unwrap(),
        );
        paired(
            "entwine",
            items,
            || legacy_entwine(black_box(trees)).unwrap(),
            || data_tree::entwine(black_box(trees)).unwrap(),
        );
        paired(
            "partition",
            items,
            || legacy_partition(black_box(&tree), 5).unwrap(),
            || data_tree::partition(black_box(&tree), 5).unwrap(),
        );
        paired(
            "dispatch",
            items,
            || legacy_dispatch(black_box(&list), black_box(&pattern)).unwrap(),
            || data_tree::dispatch(black_box(&list), black_box(&pattern)).unwrap(),
        );
    }
}

#[test]
fn compare_in_all_targets_test() {
    // Informational test-profile timings; no timing-dependent assertion.
    main();
}
