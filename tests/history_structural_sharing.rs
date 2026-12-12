//! Undo history cost with large baked (値として固定) payloads, plus exact
//! many-edit Undo/Redo round trips against an independent snapshot oracle.
//!
//! Byte counts come from a thread-local counting allocator and do not depend
//! on the build profile. Timings are printed only and never asserted.

use nodes::model::{Baked, Graph, NodeKind};
use nodes::persistence::{History, Project, same_history_document};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

thread_local! {
    static ALLOCATED: Cell<usize> = const { Cell::new(0) };
}

struct CountingAllocator;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

// SAFETY: every operation is forwarded to System unchanged. Bookkeeping only
// touches a const-initialized thread-local Cell and never allocates; accesses
// after TLS destruction are ignored.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATED.try_with(|c| c.set(c.get().saturating_add(layout.size())));
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATED.try_with(|c| c.set(c.get().saturating_add(layout.size())));
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let _ = ALLOCATED.try_with(|c| c.set(c.get().saturating_add(size)));
        unsafe { System.realloc(ptr, layout, size) }
    }
}

fn allocated() -> usize {
    ALLOCATED.with(Cell::get)
}

const NODES: usize = 2_000;
const BAKED_NODES: usize = 8;
const BAKED_VALUES: usize = 30_000;
const EDITS: usize = 1_000;

fn baked_tree(seed: usize, values: usize) -> serde_json::Value {
    let items: Vec<_> = (0..values)
        .map(|i| serde_json::json!((seed * values + i) as f64 * 0.25))
        .collect();
    serde_json::json!({"branches": [{"path": [0], "items": items}]})
}

fn large_project(baked: bool) -> Project {
    let mut graph = Graph::default();
    for i in 0..NODES {
        graph
            .add(NodeKind::Number, [(i % 50) as f32, (i / 50) as f32])
            .unwrap();
    }
    if baked {
        for (seed, node) in graph.nodes.iter_mut().take(BAKED_NODES).enumerate() {
            node.baked = Some(Baked {
                inputs: BTreeMap::new(),
                data: baked_tree(seed, BAKED_VALUES).into(),
            });
        }
    }
    Project::new("history-sharing", graph)
}

fn per(total: Duration, count: usize) -> Duration {
    total / u32::try_from(count).unwrap()
}

struct Cost {
    edit_bytes: usize,
    undo_bytes: usize,
}

/// Mirrors the editor's per-frame flow: an edit replaces the tracker
/// baseline with a copy of the live project and checkpoints the old baseline;
/// every frame (edited or idle) compares baseline and live project; each
/// Undo/Redo re-establishes the baseline with another copy.
fn measure(baked: bool) -> Cost {
    let mut project = large_project(baked);
    let mut previous = project.clone();
    let mut history = History::default();

    let bytes_before = allocated();
    let start = Instant::now();
    for step in 0..EDITS {
        let index = BAKED_NODES + step % (NODES - BAKED_NODES);
        project.graph.nodes[index]
            .params
            .insert("value".into(), step as f64 + 1000.5);
        assert!(!same_history_document(&previous, &project));
        let before = std::mem::replace(&mut previous, project.clone());
        history.checkpoint_owned(before);
    }
    let edit_time = start.elapsed();
    let edit_bytes = (allocated() - bytes_before) / EDITS;

    let start = Instant::now();
    for _ in 0..EDITS {
        assert!(same_history_document(&previous, &project));
    }
    let idle_time = start.elapsed();

    let bytes_before = allocated();
    let start = Instant::now();
    let mut undos = 0;
    while history.undo(&mut project) {
        previous = project.clone();
        undos += 1;
    }
    let undo_time = start.elapsed();
    let undo_bytes = (allocated() - bytes_before) / undos;
    let mut redos = 0;
    while history.redo(&mut project) {
        previous = project.clone();
        redos += 1;
    }
    assert_eq!(undos, redos);
    assert!(same_history_document(&previous, &project));

    println!("nodes={NODES} baked={baked} ({BAKED_NODES} trees x {BAKED_VALUES} values)");
    println!(
        "  edit: {:?}/edit, {edit_bytes} bytes allocated/edit ({EDITS} edits)",
        per(edit_time, EDITS)
    );
    println!("  idle compare: {:?}/frame", per(idle_time, EDITS));
    println!(
        "  undo: {:?}/undo, {undo_bytes} bytes allocated/undo ({undos} undos)",
        per(undo_time, undos)
    );
    Cost {
        edit_bytes,
        undo_bytes,
    }
}

#[test]
fn large_baked_graph_edit_and_undo_cost_does_not_scale_with_payload() {
    let plain = measure(false);
    let baked = measure(true);
    // Baseline copies and checkpoints must not deep-copy fixed trees: the
    // 7.7 MB of baked values may add at most a little per-node bookkeeping.
    let slack = 64 * 1024;
    assert!(
        baked.edit_bytes <= plain.edit_bytes + slack,
        "edit allocated {} bytes with baked trees, {} without",
        baked.edit_bytes,
        plain.edit_bytes
    );
    assert!(
        baked.undo_bytes <= plain.undo_bytes + slack,
        "undo allocated {} bytes with baked trees, {} without",
        baked.undo_bytes,
        plain.undo_bytes
    );
}

fn snapshot(project: &Project) -> Vec<u8> {
    serde_json::to_vec(project).unwrap()
}

fn next(seed: &mut u64) -> usize {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed >> 33) as usize
}

fn random_edit(project: &mut Project, seed: &mut u64, step: usize) {
    let len = project.graph.nodes.len();
    let index = next(seed) % len;
    match next(seed) % 7 {
        0 => {
            project.graph.nodes[index]
                .params
                .insert("value".into(), step as f64 + 0.5);
        }
        1 => project.graph.nodes[index].position[0] += 1.0,
        // Replace a fixed tree (a new shared allocation), including signed zero.
        2 => {
            let sign = if step.is_multiple_of(2) { -0.0 } else { 0.0 };
            project.graph.nodes[index].baked = Some(Baked {
                inputs: BTreeMap::new(),
                data: serde_json::json!({"items": [sign, step as f64]}).into(),
            });
        }
        3 => project.graph.nodes[index].baked = None,
        4 => {
            project
                .graph
                .add(NodeKind::Number, [step as f32, 0.0])
                .unwrap();
        }
        5 if len > 2 => {
            project.graph.nodes.remove(index);
        }
        _ => {
            project.graph.nodes[index].name = format!("n{step}");
            project.pan[1] += 1.0;
        }
    }
}

/// Many edits through the editor-style baseline flow, then every Undo and
/// every Redo must reproduce each recorded state byte-for-byte.
#[test]
fn many_edits_undo_redo_round_trips_match_full_snapshots() {
    let mut graph = Graph::default();
    for i in 0..300 {
        graph.add(NodeKind::Number, [i as f32, 0.0]).unwrap();
    }
    for (seed, node) in graph.nodes.iter_mut().step_by(25).enumerate() {
        node.baked = Some(Baked {
            inputs: BTreeMap::new(),
            data: baked_tree(seed, 64).into(),
        });
    }
    let mut project = Project::new("round-trip", graph);
    let mut previous = project.clone();
    let mut history = History::default();
    let mut states = vec![snapshot(&project)];
    let mut seed = 0x9e37_79b9_7f4a_7c15;
    for step in 0..500 {
        random_edit(&mut project, &mut seed, step);
        if !same_history_document(&previous, &project) {
            let before = std::mem::replace(&mut previous, project.clone());
            history.checkpoint_owned(before);
            states.push(snapshot(&project));
        }
    }
    assert!(states.len() > 64, "edits must exceed the history limit");
    let reachable = &states[states.len() - 65..];

    for _ in 0..3 {
        for expected in reachable.iter().rev().skip(1) {
            assert!(history.undo(&mut project));
            previous = project.clone();
            assert_eq!(&snapshot(&project), expected);
        }
        assert!(!history.undo(&mut project));
        for expected in &reachable[1..] {
            assert!(history.redo(&mut project));
            previous = project.clone();
            assert_eq!(&snapshot(&project), expected);
        }
        assert!(!history.redo(&mut project));
    }
    assert!(same_history_document(&previous, &project));

    // A new edit after partial Undo drops Redo and still restores exactly.
    for _ in 0..10 {
        assert!(history.undo(&mut project));
    }
    let branch_base = snapshot(&project);
    let before = project.clone();
    project.graph.nodes[0].baked = Some(Baked {
        inputs: BTreeMap::new(),
        data: serde_json::json!([-0.0]).into(),
    });
    assert!(history.commit_edit(before, &project));
    assert!(!history.can_redo());
    assert!(history.undo(&mut project));
    assert_eq!(snapshot(&project), branch_base);
    assert!(history.redo(&mut project));
    let restored = &project.graph.nodes[0].baked.as_ref().unwrap().data;
    assert_eq!(serde_json::to_string(restored).unwrap(), "[-0.0]");
}
