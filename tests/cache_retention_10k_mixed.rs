//! Mixed 10k-node cache retention probe, independent of private cache internals.
//! The retained mesh buffer capacity is a lower bound, not total cache bytes/RSS.
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, Mesh, NodeId, NodeKind, Value};
use std::io::{self, Write};
use std::mem::size_of;
use std::sync::{Arc, Weak};

const COUNT: usize = 10_000;
const MESHES: usize = 128;
const EDITED: usize = 64;
const DISABLED: usize = 16;
const DELETED: usize = 16;

type MeshRefs = Vec<(NodeId, Weak<Mesh>)>;

fn fixture() -> Graph {
    let mut graph = Graph::default();
    graph.add(NodeKind::Sphere, [0., 0.]).unwrap();
    graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let sphere = graph.nodes[0].clone();
    let number = graph.nodes[1].clone();
    graph.nodes = (0..COUNT)
        .map(|index| {
            let mut node = if index < MESHES {
                let mut node = sphere.clone();
                node.params.insert("radius".into(), 10. + index as f64);
                node.params.insert("segments".into(), 16.);
                node.params.insert("rings".into(), 8.);
                node
            } else {
                let mut node = number.clone();
                node.params.insert("value".into(), index as f64);
                node
            };
            node.id = index as NodeId;
            node
        })
        .collect();
    graph.next_id = COUNT as NodeId;
    graph.validate().unwrap();
    graph
}

fn mesh(evaluation: &Evaluation, id: NodeId) -> &Arc<Mesh> {
    let tree = evaluation.outputs[&id].as_ref().unwrap();
    let [Value::Mesh(mesh)] = tree.branches[&vec![0]].as_slice() else {
        panic!("expected one mesh for node {id}");
    };
    mesh
}

fn observe(graph: &Graph, evaluation: &Evaluation) -> MeshRefs {
    assert!(!evaluation.cancelled);
    assert_eq!(evaluation.outputs.len(), graph.nodes.len());
    let mut refs = Vec::new();
    for node in &graph.nodes {
        let tree = evaluation.outputs[&node.id].as_ref().unwrap();
        if node.off {
            assert!(tree.branches.is_empty());
        } else {
            assert_eq!(tree.branches.len(), 1);
            assert_eq!(tree.item_count(), 1);
            if node.kind == NodeKind::Sphere {
                let payload = mesh(evaluation, node.id);
                assert_eq!(payload.vertices.len(), 16 * 7 + 2);
                assert_eq!(payload.triangles.len(), 16 * 7 * 2);
                assert_eq!(
                    payload.vertices[0][2].to_bits(),
                    node.params["radius"].to_bits()
                );
                refs.push((node.id, Arc::downgrade(payload)));
            } else {
                assert_eq!(
                    tree.branches[&vec![0]][0].number().unwrap().to_bits(),
                    node.params["value"].to_bits()
                );
            }
        }
    }
    refs
}

fn retained(refs: &[(NodeId, Weak<Mesh>)]) -> (usize, usize) {
    refs.iter()
        .filter_map(|(_, weak)| weak.upgrade())
        .fold((0, 0), |(count, bytes), payload| {
            (
                count + 1,
                bytes
                    + payload.vertices.capacity() * size_of::<[f64; 3]>()
                    + payload.triangles.capacity() * size_of::<[u32; 3]>(),
            )
        })
}

fn record(phase: &str, evaluation: Evaluation, refs: &[(NodeId, Weak<Mesh>)]) {
    let (hits, misses, ms) = (
        evaluation.cached,
        evaluation.computed,
        evaluation.elapsed_ms,
    );
    // Drop every returned strong reference BEFORE measuring cache ownership.
    drop(evaluation);
    let (live, bytes) = retained(refs);
    let attempts = hits + misses;
    let rate = if attempts == 0 {
        "n/a".to_owned()
    } else {
        format!("{:.6}", hits as f64 / attempts as f64)
    };
    // Write directly to stdout so ordinary successful CI test runs retain metrics.
    writeln!(
        io::stdout().lock(),
        "phase={phase} hits={hits} misses={misses} hit_rate={rate} ms={ms:.3} retained_meshes={live} retained_mesh_buffer_bytes={bytes}"
    )
    .unwrap();
    assert_eq!(live, refs.len());
}

#[test]
fn mixed_ten_thousand_nodes_release_superseded_meshes_and_reuse_live_payloads() {
    let mut graph = fixture();
    let mut evaluator = Evaluator::default();
    evaluator.set_max_threads(1);

    let cold = evaluator.evaluate(&graph, &|| false);
    assert_eq!((cold.computed, cold.cached), (COUNT, 0));
    let initial = observe(&graph, &cold);
    assert_eq!(initial.len(), MESHES);
    record("cold", cold, &initial);

    let warm = evaluator.evaluate(&graph, &|| false);
    assert_eq!((warm.computed, warm.cached), (0, COUNT));
    let warm_refs = observe(&graph, &warm);
    for ((id, first), (warm_id, second)) in initial.iter().zip(&warm_refs) {
        assert_eq!(id, warm_id);
        assert!(first.ptr_eq(second), "cache copied mesh {id}");
    }
    record("warm", warm, &warm_refs);

    // Replace half the sphere results. Old allocations may not survive solely
    // through the evaluator, while unrelated meshes must remain shared.
    for node in &mut graph.nodes[..EDITED] {
        node.params.insert("radius".into(), 500. + node.id as f64);
    }
    let changed = evaluator.evaluate(&graph, &|| false);
    assert_eq!((changed.computed, changed.cached), (EDITED, COUNT - EDITED));
    let updated = observe(&graph, &changed);
    for ((id, before), (after_id, after)) in initial.iter().zip(&updated) {
        assert_eq!(id, after_id);
        if *id < EDITED as NodeId {
            assert!(!before.ptr_eq(after));
            assert!(before.upgrade().is_none(), "old revision retained: {id}");
        } else {
            assert!(before.ptr_eq(after));
        }
    }
    record("edit", changed, &updated);

    // Disabled nodes are not attempts; deleted IDs are absent from the graph.
    // Retain only node descriptors, not their output Arcs.
    for node in &mut graph.nodes[..DISABLED] {
        node.off = true;
    }
    let removed: Vec<_> = graph.nodes.drain(DISABLED..DISABLED + DELETED).collect();
    graph.validate().unwrap();
    let reduced = evaluator.evaluate(&graph, &|| false);
    assert_eq!(
        (reduced.computed, reduced.cached),
        (0, COUNT - DISABLED - DELETED)
    );
    let reduced_refs = observe(&graph, &reduced);
    assert_eq!(reduced_refs.len(), MESHES - DISABLED - DELETED);
    for (id, old) in &updated[..DISABLED + DELETED] {
        assert!(
            old.upgrade().is_none(),
            "disabled/deleted mesh retained: {id}"
        );
    }
    record("disable_delete", reduced, &reduced_refs);

    // Restore the old IDs with different semantic inputs (e.g. undo/reuse).
    // No stale cached result may be returned, even though the IDs are identical.
    for node in &mut graph.nodes[..DISABLED] {
        node.off = false;
        node.params.insert("radius".into(), 900. + node.id as f64);
    }
    for mut node in removed {
        node.params.insert("radius".into(), 900. + node.id as f64);
        graph.nodes.push(node);
    }
    graph.nodes.sort_unstable_by_key(|node| node.id);
    graph.validate().unwrap();
    let restored = evaluator.evaluate(&graph, &|| false);
    assert_eq!(
        (restored.computed, restored.cached),
        (DISABLED + DELETED, COUNT - DISABLED - DELETED)
    );
    let restored_refs = observe(&graph, &restored);
    assert_eq!(restored_refs.len(), MESHES);
    for ((id, old), (new_id, new)) in updated.iter().zip(&restored_refs) {
        assert_eq!(id, new_id);
        assert_eq!(old.ptr_eq(new), *id >= (DISABLED + DELETED) as NodeId);
    }
    record("restore", restored, &restored_refs);

    graph.nodes.clear();
    let empty = evaluator.evaluate(&graph, &|| false);
    assert!(!empty.cancelled);
    assert!(empty.outputs.is_empty());
    assert_eq!((empty.computed, empty.cached), (0, 0));
    assert_eq!(retained(&restored_refs), (0, 0));
    record("empty", empty, &[]);
}
