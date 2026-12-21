use super::*;
use crate::model::{Baked, NodeKind};
use std::time::Instant;

fn exact(a: &Project, b: &Project) -> bool {
    serde_json::to_vec(a).unwrap() == serde_json::to_vec(b).unwrap()
}

fn exact_document(a: &Project, b: &Project) -> bool {
    let mut a = a.clone();
    a.pan = b.pan;
    a.zoom = b.zoom;
    exact(&a, b)
}

fn number_graph(count: usize) -> Project {
    let mut graph = Graph::default();
    for _ in 0..count {
        graph.add(NodeKind::Number, [0., 0.]).unwrap();
    }
    Project::new("history", graph)
}

// Independent snapshot oracle: no production diff/equality helpers.
#[derive(Default)]
struct Oracle {
    undo: Vec<Project>,
    redo: Vec<Project>,
}

impl Oracle {
    fn checkpoint(&mut self, before: Project) {
        if self.undo.last().is_none_or(|tip| !exact(tip, &before)) {
            self.undo.push(before);
            if self.undo.len() > HISTORY_LIMIT {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
    }

    fn undo(&mut self, project: &mut Project) -> bool {
        if let Some(previous) = self.undo.pop() {
            self.redo.push(std::mem::replace(project, previous));
            true
        } else {
            false
        }
    }

    fn redo(&mut self, project: &mut Project) -> bool {
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(project, next));
            true
        } else {
            false
        }
    }
}

fn random(seed: &mut u64) -> usize {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed >> 32) as usize
}

fn random_edit(project: &mut Project, seed: &mut u64) {
    let choice = random(seed);
    let graph = &mut project.graph;
    let numbers: Vec<_> = graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Number)
        .map(|n| n.id)
        .collect();
    let adds: Vec<_> = graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Add)
        .map(|n| n.id)
        .collect();
    match choice % 12 {
        0 | 1 if graph.nodes.len() < 120 => {
            let kind = if choice.is_multiple_of(2) {
                NodeKind::Number
            } else {
                NodeKind::Add
            };
            graph.add(kind, [0., 0.]).unwrap();
        }
        2 if !graph.nodes.is_empty() => {
            let id = graph.nodes[choice % graph.nodes.len()].id;
            graph.remove(id);
        }
        3 if !numbers.is_empty() => {
            let node = graph.node_mut(numbers[choice % numbers.len()]).unwrap();
            let value = match random(seed) % 4 {
                0 => -0.0,
                1 => 0.0,
                _ => (choice % 100) as f64,
            };
            node.params.insert("value".into(), value);
        }
        4 if !numbers.is_empty() && !adds.is_empty() => {
            let from = numbers[choice % numbers.len()];
            let to = adds[random(seed) % adds.len()];
            graph.connect(from, to, "a").unwrap();
        }
        5 if !adds.is_empty() => {
            graph.disconnect(adds[choice % adds.len()], "a");
        }
        6 => {
            // One logical edit with changes to multiple nodes and metadata.
            for node in graph
                .nodes
                .iter_mut()
                .filter(|n| n.kind == NodeKind::Number)
            {
                node.params.insert("value".into(), (choice % 100) as f64);
            }
            project.name = format!("edit {}", choice % 100);
        }
        7 if !graph.nodes.is_empty() => {
            let len = graph.nodes.len();
            graph.nodes.swap(choice % len, random(seed) % len);
        }
        8 => {
            project.pan = [(choice % 100) as f32, 0.];
            project.zoom = 2.;
        }
        9 if !numbers.is_empty() => {
            project.toggle_control(numbers[choice % numbers.len()]);
        }
        10 => {
            project.name = format!("name {}", choice % 100);
        }
        _ => {}
    }
}

#[test]
fn randomized_transactions_match_full_snapshot_oracle() {
    let mut history = History::default();
    let mut oracle = Oracle::default();
    let mut project = number_graph(5);
    let mut expected = project.clone();
    let mut seed = 0xa1f3_092a_9c41_b6d7;
    for step in 0..2500 {
        match random(&mut seed) % 10 {
            0 | 1 => {
                assert_eq!(history.undo(&mut project), oracle.undo(&mut expected));
            }
            2 => {
                assert_eq!(history.redo(&mut project), oracle.redo(&mut expected));
            }
            3 => {
                let result = history.transaction(&mut project, |p| {
                    p.graph.add(NodeKind::Add, [1., 2.]).unwrap();
                    p.name = "failed edit".into();
                    Err("rollback")
                });
                assert_eq!(result, Err("rollback"));
            }
            _ => {
                let before = project.clone();
                let oracle_before = expected.clone();
                let mut oracle_seed = seed;
                random_edit(&mut project, &mut seed);
                random_edit(&mut expected, &mut oracle_seed);
                assert_eq!(seed, oracle_seed);
                let changed = !exact_document(&oracle_before, &expected);
                if changed && step % 2 == 0 {
                    // Also exercise the existing pre-edit checkpoint contract.
                    history.checkpoint_owned(before);
                } else {
                    assert_eq!(history.commit_edit(before, &project), changed);
                }
                if changed {
                    oracle.checkpoint(oracle_before);
                }
            }
        }
        assert!(exact(&project, &expected), "state mismatch at step {step}");
        assert_eq!(history.can_undo(), !oracle.undo.is_empty());
        assert_eq!(history.can_redo(), !oracle.redo.is_empty());
        project.validate().unwrap();
    }
}

#[test]
fn full_metadata_and_nested_parameter_bits_survive_both_directions() {
    let mut project = number_graph(3);
    let id = project.graph.nodes[0].id;
    let mut inner = number_graph(1).graph;
    inner.nodes[0].params.insert("value".into(), -0.);
    project.graph.clusters.push(ClusterDef {
        id: 9,
        name: "cluster".into(),
        output: inner.nodes[0].id,
        graph: inner,
        inputs: Vec::new(),
    });
    project.graph.nodes[0].params.insert("value".into(), -0.);
    project.graph.nodes[0].baked = Some(Baked {
        inputs: BTreeMap::new(),
        data: serde_json::json!({"items": [-0.0]}).into(),
    });
    project.graph.notes.push(Note {
        text: "note".into(),
        position: [-0., 0.],
        title: String::new(),
    });
    project.graph.groups.push(Group {
        name: "group".into(),
        color: [1, 2, 3],
        nodes: vec![id],
        description: String::new(),
        collapsed: false,
    });
    project.controls.push(id);
    project.pan = [-0., 1.];
    let a = project.clone();
    let mut history = History::default();
    history.checkpoint(&project);

    project.graph.nodes[0].params.insert("value".into(), 0.);
    project.graph.nodes[0].baked.as_mut().unwrap().data =
        serde_json::json!({"items": [0.0]}).into();
    project.graph.clusters[0].graph.nodes[0]
        .params
        .insert("value".into(), 0.);
    project.graph.notes[0].position[0] = 0.;
    project.pan[0] = 0.;
    let b = project.clone();
    history.checkpoint(&project);

    project.graph.nodes.reverse();
    project.graph.remove(id);
    project.graph.add(NodeKind::Add, [1., 2.]).unwrap();
    project.graph.clusters.clear();
    project.graph.notes.clear();
    project.graph.groups.clear();
    project.controls.clear();
    project.name = "after".into();
    let c = project.clone();

    assert!(exact(history.undo_replacing(&mut project).unwrap(), &c));
    assert!(exact(&project, &b));
    assert!(exact(history.undo_replacing(&mut project).unwrap(), &b));
    assert!(exact(&project, &a));
    assert!(exact(history.redo_replacing(&mut project).unwrap(), &a));
    assert!(exact(&project, &b));
    assert!(exact(history.redo_replacing(&mut project).unwrap(), &b));
    assert!(exact(&project, &c));
}

#[test]
fn transactions_preserve_redo_on_noop_or_error_and_group_success() {
    let mut history = History::default();
    let mut project = number_graph(1);
    let initial = project.clone();
    let result = history.transaction(&mut project, |p| -> Result<(), String> {
        let source = p.graph.nodes[0].id;
        let add = p.graph.add(NodeKind::Add, [1., 2.])?;
        p.graph.connect(source, add, "a")?;
        p.graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("value".into(), 3.);
        Ok(())
    });
    assert_eq!(result, Ok(true));
    let edited = project.clone();
    assert!(history.undo(&mut project));
    assert!(exact(&project, &initial));
    assert!(!history.can_undo());
    assert_eq!(
        history.transaction(&mut project, |p| -> Result<(), ()> {
            p.pan = [20., 30.];
            Ok(())
        }),
        Ok(false)
    );
    assert!(history.can_redo());
    let navigated = project.clone();
    assert_eq!(
        history.transaction(&mut project, |p| {
            p.graph.nodes.clear();
            p.controls.clear();
            Err("failed")
        }),
        Err("failed")
    );
    assert!(exact(&project, &navigated));
    assert!(history.can_redo());
    assert!(history.redo(&mut project));
    assert!(exact(&project, &edited));

    assert!(history.undo(&mut project));
    let before = project.clone();
    project.name = "branch".into();
    assert!(history.commit_edit(before, &project));
    assert!(!history.can_redo());
    assert!(history.undo(&mut project));
    assert!(exact(&project, &navigated));
    history.clear();
    assert!(!history.can_undo() && !history.can_redo());
}

#[test]
fn isolated_signed_zero_edits_are_not_deduplicated() {
    for baked in [false, true] {
        let mut project = number_graph(1);
        if baked {
            project.graph.nodes[0].baked = Some(Baked {
                inputs: BTreeMap::new(),
                data: serde_json::json!([-0.0]).into(),
            });
        } else {
            project.graph.nodes[0].params.insert("value".into(), -0.);
        }
        let initial = project.clone();
        let mut history = History::default();
        let before = project.clone();
        if baked {
            project.graph.nodes[0].baked.as_mut().unwrap().data = serde_json::json!([0.0]).into();
        } else {
            project.graph.nodes[0].params.insert("value".into(), 0.);
        }
        assert!(history.commit_edit(before, &project));
        let zero = project.clone();
        let before = project.clone();
        project.name = "next".into();
        assert!(history.commit_edit(before, &project));
        assert!(history.undo(&mut project));
        assert!(exact(&project, &zero));
        assert!(history.undo(&mut project));
        assert!(exact(&project, &initial));
        assert!(history.redo(&mut project));
        assert!(exact(&project, &zero));
    }
}

#[test]
fn order_patch_compresses_middle_deletion_and_preserves_duplicates() {
    let older: Vec<u64> = (0..4096).collect();
    let mut newer = older.clone();
    newer.remove(100);
    let patch = KeyedPatch::between(older.clone(), &newer, |x| *x, |a, b| a == b);
    assert_eq!(patch.retained_payloads(), 1);
    match &patch {
        KeyedPatch::Reordered { runs, .. } => assert_eq!(runs.len(), 3),
        KeyedPatch::SameOrder(_) => panic!("expected order change"),
    }
    patch.restore(&mut newer);
    assert_eq!(newer, older);

    let older = vec![1, 2, 1, 3];
    let mut newer = vec![1, 3, 1];
    let patch = KeyedPatch::between(older.clone(), &newer, |x| *x, |a, b| a == b);
    patch.restore(&mut newer);
    assert_eq!(newer, older);
}

fn retained_nodes(stack: &SnapshotStack) -> usize {
    stack.tip.as_ref().map_or(0, |p| p.graph.nodes.len())
        + stack
            .older
            .iter()
            .map(|patch| patch.nodes.retained_payloads())
            .sum::<usize>()
}

#[test]
fn sparse_edits_keep_one_tip_and_only_changed_node_payloads() {
    const NODES: usize = 2048;
    let mut project = number_graph(NODES);
    let mut history = History::default();
    for step in 0..HISTORY_LIMIT + 10 {
        history.checkpoint(&project);
        project.graph.nodes[step % NODES]
            .params
            .insert("value".into(), (step + 1) as f64);
    }
    assert_eq!(history.undo.older.len(), HISTORY_LIMIT - 1);
    assert_eq!(retained_nodes(&history.undo), NODES + HISTORY_LIMIT - 1);
    for _ in 0..HISTORY_LIMIT {
        assert!(history.undo(&mut project));
    }
    assert!(!history.can_undo());
    assert_eq!(retained_nodes(&history.redo), NODES + HISTORY_LIMIT - 1);
    for _ in 0..HISTORY_LIMIT {
        assert!(history.redo(&mut project));
    }
    assert!(!history.can_redo());
    assert_eq!(retained_nodes(&history.undo), NODES + HISTORY_LIMIT - 1);
    assert_eq!(
        project.graph.nodes[HISTORY_LIMIT + 9].params["value"],
        (HISTORY_LIMIT + 10) as f64
    );
}

// Run each mode in a separate process. The inline byte estimate excludes
// allocator overhead and heap allocations in strings/maps/baked values.
#[test]
#[ignore = "manual long-session timing and memory benchmark"]
fn history_long_session_benchmark() {
    const NODES: usize = 4096;
    const EDITS: usize = 2000;
    let baseline = std::env::var_os("NODES_HISTORY_BASELINE").is_some();
    let mut project = number_graph(NODES);
    let mut history = History::default();
    let mut oracle = Oracle::default();
    let start = Instant::now();
    for step in 0..EDITS {
        if baseline {
            // Match the former owned full-snapshot path, including the
            // structural and bitwise duplicate check.
            let before = project.clone();
            if oracle.undo.last().is_none_or(|previous| {
                previous != &before
                    || !crate::persistence::same_parameter_bits(&previous.graph, &before.graph)
            }) {
                oracle.undo.push(before);
                if oracle.undo.len() > HISTORY_LIMIT {
                    oracle.undo.remove(0);
                }
            }
        } else {
            history.checkpoint_owned(project.clone());
        }
        project.graph.nodes[step % NODES]
            .params
            .insert("value".into(), (step + 1) as f64);
    }
    let checkpoint_time = start.elapsed();
    let payloads = if baseline {
        oracle.undo.iter().map(|p| p.graph.nodes.len()).sum()
    } else {
        retained_nodes(&history.undo)
    };
    let start = Instant::now();
    for _ in 0..HISTORY_LIMIT {
        if baseline {
            assert!(oracle.undo(&mut project));
        } else {
            assert!(history.undo(&mut project));
        }
    }
    for _ in 0..HISTORY_LIMIT {
        if baseline {
            assert!(oracle.redo(&mut project));
        } else {
            assert!(history.redo(&mut project));
        }
    }
    println!("baseline={baseline} edits={EDITS} nodes={NODES} checkpoint_time={checkpoint_time:?}");
    println!(
        "undo_redo_time={:?} retained_node_payloads={payloads} inline_node_bytes={}",
        start.elapsed(),
        payloads * std::mem::size_of::<Node>()
    );
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        for line in status
            .lines()
            .filter(|line| line.starts_with("VmRSS:") || line.starts_with("VmHWM:"))
        {
            println!("{line}");
        }
    }
}

#[test]
fn insertion_result_distinguishes_duplicates_and_eviction() {
    let mut history = History::default();
    let mut project = Project::new("initial", Graph::default());
    assert!(history.checkpoint_owned_recorded(project.clone()));
    assert!(!history.checkpoint_owned_recorded(project.clone()));
    for i in 0..HISTORY_LIMIT {
        project.name = format!("step {i}");
        assert!(history.checkpoint_owned_recorded(project.clone()));
    }
    assert!(!history.checkpoint_owned_recorded(project.clone()));
    let mut count = 0;
    while history.undo(&mut project) {
        count += 1;
    }
    assert_eq!(count, HISTORY_LIMIT);
}
