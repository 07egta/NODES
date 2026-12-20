//! Exercise the built-in measurement nodes through the real evaluator and project codec.
use nodes::engine::{Evaluation, Evaluator};
use nodes::kernel_bridge::BrepValue;
use nodes::model::{Graph, NodeId, NodeKind, Value};
use nodes::persistence::{self, Project};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

fn single(result: &Evaluation, id: NodeId) -> &Value {
    let tree = result.outputs[&id].as_ref().unwrap();
    assert_eq!(tree.branches.len(), 1);
    let [value] = tree.branches[&vec![0]].as_slice() else {
        panic!("expected one value at node {id}");
    };
    value
}

fn brep(result: &Evaluation, id: NodeId) -> &Arc<BrepValue> {
    let Value::Brep(b) = single(result, id) else {
        panic!("expected B-rep at node {id}");
    };
    assert!(b.is_closed() && b.native_is_closed() && !b.body().is_mesh());
    b
}

fn point(result: &Evaluation, id: NodeId) -> [f64; 3] {
    let Value::Point(v) = single(result, id) else {
        panic!("expected point at node {id}");
    };
    *v
}

fn set_params(graph: &mut Graph, id: NodeId, params: &[(&str, f64)]) {
    for &(key, value) in params {
        graph.node_mut(id).unwrap().params.insert(key.into(), value);
    }
}

fn measured(result: &Evaluation, area: NodeId, centroid: NodeId, volume: NodeId) -> [u64; 5] {
    let [x, y, z] = point(result, centroid).map(f64::to_bits);
    [
        single(result, area).number().unwrap().to_bits(),
        single(result, volume).number().unwrap().to_bits(),
        x,
        y,
        z,
    ]
}

struct Scratch(PathBuf);
impl Scratch {
    fn create() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("nodes-mass-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn area_then_new_centroid_share_native_body_but_translation_and_reopen_recompute() {
    let mut graph = Graph::default();
    let shape = graph.add(NodeKind::ExactTorus, [0., 0.]).unwrap();
    let moved = graph.add(NodeKind::ExactMove, [200., 0.]).unwrap();
    let area = graph.add(NodeKind::ExactArea, [400., 0.]).unwrap();
    let volume = graph.add(NodeKind::ExactVolume, [400., 120.]).unwrap();
    set_params(&mut graph, shape, &[("major", 20.), ("minor", 3.)]);
    set_params(&mut graph, moved, &[("x", 3.), ("y", -7.), ("z", 11.)]);
    for (from, to) in [(shape, moved), (moved, area), (moved, volume)] {
        graph.connect(from, to, "brep").unwrap();
    }
    let go = &|| false;
    let mut reused = Evaluator::default();
    let before = reused.evaluate(&graph, go);
    assert!(!before.cancelled);
    let original = Arc::clone(brep(&before, shape));
    let first = Arc::clone(brep(&before, moved));
    assert!(first.body().certified_area(go).is_none());
    assert!(single(&before, area).number().unwrap() > 2300.);

    let centroid = graph.add(NodeKind::ExactCentroid, [400., 240.]).unwrap();
    graph.connect(moved, centroid, "brep").unwrap();
    let added = reused.evaluate(&graph, go);
    assert!(!added.cancelled);
    assert!(Arc::ptr_eq(&first, brep(&added, moved)));
    assert!(added.node_timings[&moved].cached && added.node_timings[&area].cached);
    assert!(!added.node_timings[&centroid].cached);
    let check_centroid = |result, expected: [f64; 3]| {
        let actual = point(result, centroid);
        for (actual, expected) in actual.into_iter().zip(expected) {
            assert!((actual - expected).abs() < 0.03, "{actual} vs {expected}");
        }
    };
    check_centroid(&added, [3., -7., 11.]);
    let independent = Evaluator::default().evaluate(&graph, go);
    assert!(!independent.cancelled);
    assert_eq!(
        measured(&added, area, centroid, volume),
        measured(&independent, area, centroid, volume)
    );

    set_params(&mut graph, moved, &[("x", -5.), ("y", 13.), ("z", 2.)]);
    let after = reused.evaluate(&graph, go);
    assert!(!after.cancelled);
    assert!(Arc::ptr_eq(&original, brep(&after, shape)));
    assert!(!Arc::ptr_eq(&first, brep(&after, moved)));
    for id in [moved, area, centroid, volume] {
        assert!(!after.node_timings[&id].cached, "stale node {id}");
    }
    check_centroid(&after, [-5., 13., 2.]);
    check_centroid(&added, [3., -7., 11.]);

    let scratch = Scratch::create();
    let path = scratch.0.join("質量計算.morph");
    let project = Project::new("質量計算", graph);
    persistence::save(&path, &project).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    drop(project);
    drop(reused);
    let loaded = persistence::load(&path).unwrap();
    let loaded_result = Evaluator::default().evaluate(&loaded.graph, go);
    assert!(!loaded_result.cancelled);
    assert_eq!(
        measured(&after, area, centroid, volume),
        measured(&loaded_result, area, centroid, volume)
    );
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}
