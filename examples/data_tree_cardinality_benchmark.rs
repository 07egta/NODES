//! Standalone scalar Data Tree cardinality benchmark. See the development note.
use nodes::data_tree::{self as dt, PortTransform};
use nodes::data_tree_nodes::run_list;
use nodes::model::{MAX_ITEMS, MAX_TOTAL_WEIGHT, NodeKind, Tree, Value};
use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

// Only this executable is instrumented; production allocation is unchanged.
// Counters track requested live heap bytes, not allocator reservation or RSS.
struct CountingAllocator;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn add_bytes(bytes: usize) {
    let live = LIVE.fetch_add(bytes, Relaxed) + bytes;
    PEAK.fetch_max(live, Relaxed);
}

// SAFETY: every allocation operation forwards the original pointer/layout
// unchanged to System. Counters never allocate or panic inside the allocator.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: caller supplies a valid GlobalAlloc layout.
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            add_bytes(layout.size());
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: caller supplies a valid GlobalAlloc layout.
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            add_bytes(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        // SAFETY: caller supplies the original allocation and layout.
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: caller satisfies System's reallocation contract.
        let next = unsafe { System.realloc(ptr, layout, new_size) };
        if !next.is_null() {
            if new_size >= layout.size() {
                add_bytes(new_size - layout.size());
            } else {
                LIVE.fetch_sub(layout.size() - new_size, Relaxed);
            }
        }
        next
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const BRANCH_COUNTS: [usize; 4] = [1, 64, 1024, 4096];
const TOTAL_COUNTS: [usize; 4] = [0, 256, 4096, 8192];
const BRANCH_LIMIT: usize = 4096;
const ITEM_LIMIT: usize = 8192;
const SAMPLES: usize = 21;
const WARMUP: usize = 3;
const LOOKUPS: usize = 4096;
const OBSERVED_HEAP_LIMIT: usize = 64 * 1024 * 1024;

fn check_case(branches: usize, total: usize) -> Result<(), String> {
    if branches == 0
        || branches > BRANCH_LIMIT.min(MAX_ITEMS)
        || total > ITEM_LIMIT.min(MAX_ITEMS / 2)
        || 3 * branches + 2 * total > MAX_TOTAL_WEIGHT / 2
    {
        return Err("benchmark cardinality exceeds fixed scalar budget".into());
    }
    Ok(())
}

fn branch_len(branch: usize, branches: usize, total: usize) -> usize {
    total / branches + usize::from(branch < total % branches)
}

fn fixture(branches: usize, total: usize) -> Result<Tree, String> {
    check_case(branches, total)?;
    let mut next = 0;
    let tree = Tree {
        branches: (0..branches)
            .map(|b| {
                let len = branch_len(b, branches, total);
                let values = (next..next + len)
                    .map(|n| Value::Number(n as f64))
                    .collect();
                next += len;
                (vec![7, b as u32], values)
            })
            .collect(),
    };
    dt::validate_topology(&tree)?;
    Ok(tree)
}

fn check_fixture(tree: &Tree, branches: usize, total: usize) {
    assert_eq!(tree.branches.len(), branches);
    assert_eq!(tree.item_count(), total);
    let mut next = 0;
    for b in 0..branches {
        let list = dt::branch(tree, &[7, b as u32]).expect("branch must exist");
        assert_eq!(list.len(), branch_len(b, branches, total));
        for value in list {
            assert_eq!(*value, Value::Number(next as f64));
            next += 1;
        }
    }
    assert_eq!(next, total);
}

#[derive(Clone, Copy)]
enum Probe {
    BranchHit,
    BranchMiss,
    ItemHit,
    ItemMiss,
}

fn probe(tree: &Tree, branches: usize, total: usize, mode: Probe) -> usize {
    let mut hits = 0;
    for i in 0..LOOKUPS {
        let b = match mode {
            Probe::ItemHit => (i * 4051) % branches.min(total),
            _ => (i * 4051) % branches,
        };
        let path = [7, b as u32];
        let found = match mode {
            Probe::BranchHit => black_box(dt::branch(tree, black_box(&path))).is_some(),
            Probe::BranchMiss => black_box(dt::branch(tree, black_box(&[8, b as u32]))).is_some(),
            Probe::ItemHit => {
                let index = (i * 17) % branch_len(b, branches, total);
                black_box(dt::item(tree, black_box(&path), black_box(index))).is_some()
            }
            Probe::ItemMiss => {
                black_box(dt::item(tree, black_box(&path), black_box(usize::MAX))).is_some()
            }
        };
        hits += usize::from(found);
    }
    hits
}

// Exercise the supported list adapter once per existing path. This is not
// graph evaluation or an assertion about Grasshopper's Duplicate Data semantics.
fn duplicate(tree: &Tree, kind: NodeKind) -> Result<Tree, String> {
    dt::validate_topology(tree)?;
    check_case(tree.branches.len(), tree.item_count())?;
    let mut result = Tree::default();
    let mut remaining = MAX_ITEMS;
    let mut weight = MAX_TOTAL_WEIGHT / 2;
    for (path, list) in &tree.branches {
        let count = match kind {
            NodeKind::DuplicateData => 2,
            NodeKind::RepeatData => 2 * list.len(),
            _ => return Err("unsupported benchmark operation".into()),
        };
        weight = weight.checked_sub(path.len() + 1).ok_or("path budget")?;
        let setting = [Value::Number(count as f64)];
        let out = run_list(kind, &[list, &setting], remaining, weight, &|| false)?;
        remaining = remaining.checked_sub(out.len()).ok_or("item budget")?;
        // Only scalar numbers occur in this fixture (one logical weight each).
        weight = weight.checked_sub(out.len()).ok_or("weight budget")?;
        result.branches.insert(path.clone(), out);
    }
    dt::validate_topology(&result)?;
    Ok(result)
}

fn check_duplicate(input: &Tree, output: &Tree) {
    assert_eq!(output.branches.len(), input.branches.len());
    assert_eq!(output.item_count(), 2 * input.item_count());
    for (path, list) in &input.branches {
        let out = dt::branch(output, path).expect("output path must exist");
        assert_eq!(out.len(), 2 * list.len());
        assert_eq!(&out[..list.len()], list.as_slice());
        assert_eq!(&out[list.len()..], list.as_slice());
    }
}

// Separate measurement from correctness verification. Retain the result until
// after reading counters; do not time its destruction, reporting or warm-up.
fn measure<T>(
    label: &str,
    branches: usize,
    total: usize,
    calls: usize,
    mut work: impl FnMut() -> Result<T, String>,
) -> Result<(), String> {
    for _ in 0..WARMUP {
        drop(black_box(work()?));
    }
    let mut times = [0u128; SAMPLES];
    let mut baseline_max = 0;
    let mut peak_max = 0;
    let mut retained_max = 0;
    for time in &mut times {
        let baseline = LIVE.load(Relaxed);
        PEAK.store(baseline, Relaxed);
        let start = Instant::now();
        let output = black_box(work()?);
        *time = start.elapsed().as_nanos();
        let live = LIVE.load(Relaxed);
        let peak = PEAK.load(Relaxed).saturating_sub(baseline);
        baseline_max = baseline_max.max(baseline);
        peak_max = peak_max.max(peak);
        retained_max = retained_max.max(live.saturating_sub(baseline));
        drop(output);
        if peak > OBSERVED_HEAP_LIMIT {
            return Err("observed incremental heap exceeds 64 MiB; stopped".into());
        }
    }
    times.sort_unstable();
    let p50 = times[SAMPLES / 2];
    let p95 = times[(SAMPLES * 95).div_ceil(100) - 1];
    println!(
        "{label},{branches},{total},{calls},{SAMPLES},{p50},{p95},{baseline_max},{peak_max},{retained_max}"
    );
    Ok(())
}

fn verify_case(tree: &Tree, branches: usize, total: usize) -> Result<(), String> {
    check_fixture(tree, branches, total);
    assert_eq!(tree.clone(), *tree);
    assert_eq!(dt::apply_transform(tree, PortTransform::None)?, *tree);
    assert_eq!(probe(tree, branches, total, Probe::BranchHit), LOOKUPS);
    assert_eq!(probe(tree, branches, total, Probe::BranchMiss), 0);
    assert_eq!(probe(tree, branches, total, Probe::ItemMiss), 0);
    if total > 0 {
        assert_eq!(probe(tree, branches, total, Probe::ItemHit), LOOKUPS);
    }
    for kind in [NodeKind::DuplicateData, NodeKind::RepeatData] {
        check_duplicate(tree, &duplicate(tree, kind)?);
    }
    check_fixture(tree, branches, total);
    Ok(())
}

fn main() -> Result<(), String> {
    println!(
        "operation,branches,total_items,calls_per_sample,samples,p50_ns,p95_ns,baseline_heap_bytes_max,incremental_peak_heap_bytes_max,retained_heap_bytes_max"
    );
    for branches in BRANCH_COUNTS {
        for total in TOTAL_COUNTS {
            measure("build_validate", branches, total, 1, || {
                fixture(black_box(branches), black_box(total))
            })?;
            let tree = fixture(branches, total)?;
            verify_case(&tree, branches, total)?;
            for (name, mode) in [
                ("branch_hit", Probe::BranchHit),
                ("branch_miss", Probe::BranchMiss),
                ("item_hit", Probe::ItemHit),
                ("item_miss", Probe::ItemMiss),
            ] {
                if matches!(mode, Probe::ItemHit) && total == 0 {
                    continue;
                }
                measure(name, branches, total, LOOKUPS, || {
                    Ok(probe(black_box(&tree), branches, total, mode))
                })?;
            }
            measure("clone", branches, total, 1, || Ok(black_box(&tree).clone()))?;
            measure("validated_clone", branches, total, 1, || {
                dt::apply_transform(black_box(&tree), PortTransform::None)
            })?;
            for (name, kind) in [
                ("duplicate_data", NodeKind::DuplicateData),
                ("repeat_data", NodeKind::RepeatData),
            ] {
                measure(name, branches, total, 1, || {
                    duplicate(black_box(&tree), kind)
                })?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_and_sparse_cases_preserve_values_and_paths() -> Result<(), String> {
        for (branches, total) in [(1, 0), (1, 3), (8, 3), (8, 16)] {
            verify_case(&fixture(branches, total)?, branches, total)?;
        }
        Ok(())
    }

    #[test]
    fn limits_reject_before_allocation() {
        assert!(fixture(0, 0).is_err());
        assert!(fixture(BRANCH_LIMIT + 1, 0).is_err());
        assert!(fixture(1, ITEM_LIMIT + 1).is_err());
        for b in BRANCH_COUNTS {
            for t in TOTAL_COUNTS {
                assert!(check_case(b, t).is_ok());
            }
        }
    }
}
