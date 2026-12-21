//! Standalone allocation probe for the actual ordinary port summary implementation.
//! The measured region excludes the source fixture and egui itself.
#[path = "../src/data_view/inspection.rs"]
mod inspection;

use nodes::model::{Mesh, Tree, Value};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::sync::Arc;

thread_local! {
    static COUNTER: Cell<Option<usize>> = const { Cell::new(None) };
}

struct CountingAllocator;

fn record(bytes: usize) {
    let _ = COUNTER.try_with(|counter| {
        if let Some(previous) = counter.get() {
            counter.set(Some(previous.saturating_add(bytes)));
        }
    });
}

// SAFETY: allocation and deallocation use the same System allocator;
// the thread-local counter stores only a fixed-size integer and does not allocate.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            record(layout.size());
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            record(layout.size());
        }
        ptr
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let next = unsafe { System.realloc(ptr, layout, new_size) };
        if !next.is_null() {
            record(new_size);
        }
        next
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn measure<T>(f: impl FnOnce() -> T) -> (T, usize) {
    COUNTER.with(|counter| {
        assert!(counter.get().is_none());
        counter.set(Some(0));
    });
    let value = black_box(f());
    let allocated = COUNTER.with(|counter| counter.replace(None).unwrap());
    (value, allocated)
}

#[test]
fn mixed_sparse_tree_has_exact_counts_including_empty_branches() {
    let mut tree = Tree::default();
    tree.branches.insert(vec![0, 2], vec![Value::Number(0.)]);
    tree.branches.insert(vec![5], vec![]);
    tree.branches.insert(
        vec![9, 1, 4],
        vec![Value::Point([1., 2., 3.]), Value::Number(-2.)],
    );
    let summary = inspection::Summary::from_tree(&tree);
    assert_eq!(summary.branches, 3);
    assert_eq!(summary.items, 3);
    assert_eq!(summary.empty_branches, 1);
    assert_eq!(summary.counts, [2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(summary.kind_text(), "型（全要素）: 数値 2 · 点 1");
    assert_eq!(
        inspection::Summary::from_tree(&Tree::default()).kind_text(),
        "型（全要素）: 値なし"
    );
    assert_eq!(inspection::path_preview(&[]), "{}");
    assert_eq!(inspection::path_preview(&[9, 1, 4]), "{9;1;4}");
}

#[test]
fn large_source_is_borrowed_and_summary_allocation_is_constant() {
    let mesh = Arc::new(Mesh {
        vertices: vec![[1., 2., 3.]; 10_000],
        triangles: vec![[0, 1, 2]; 1_000],
    });
    let mut tree = Tree::default();
    tree.branches.insert(vec![2], vec![]);
    tree.branches
        .insert(vec![7, 3], vec![Value::Mesh(Arc::clone(&mesh)); 250_000]);
    tree.branches.insert(vec![100], vec![Value::Number(4.)]);
    let refs = Arc::strong_count(&mesh);
    let (summary, bytes) = measure(|| inspection::Summary::from_tree(black_box(&tree)));
    assert_eq!(bytes, 0, "summary construction must not allocate");
    assert_eq!(summary.branches, 3);
    assert_eq!(summary.empty_branches, 1);
    assert_eq!(summary.items, 250_001);
    assert_eq!(
        summary.counts,
        [1, 0, 0, 250_000, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    );
    assert_eq!(Arc::strong_count(&mesh), refs);
    assert_eq!(
        std::mem::size_of_val(&summary),
        // branches, items, empty_branches and one count per kind (13 since
        // the Path, Null and Text value types were added).
        16 * std::mem::size_of::<usize>()
    );
    let (text, text_bytes) = measure(|| summary.kind_text());
    assert!(text.contains("250000"));
    assert!(
        text_bytes <= 4096,
        "summary text allocated {text_bytes} bytes"
    );

    let deep = vec![u32::MAX; 100_000];
    let (preview, path_bytes) = measure(|| inspection::path_preview(&deep));
    assert!(preview.ends_with("(100000 段)"));
    assert!(preview.len() < 128);
    assert!(
        path_bytes <= 1024,
        "path preview allocated {path_bytes} bytes"
    );
    eprintln!(
        "items={} aggregate_allocated_bytes={bytes} text_allocated_bytes={text_bytes} path_allocated_bytes={path_bytes}",
        summary.items
    );
}
