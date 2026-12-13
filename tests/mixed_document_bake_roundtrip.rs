//! Regression boundary for the currently supported "mixed" node graph and fixed
//! geometry in the ordinary v1 .morph document. A separate native CAD scene and
//! object-to-node references are NOT part of v1 (see the accompanying runbook).
use nodes::engine::Evaluator;
use nodes::model::{Graph, Mesh, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{self, Project};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(1);

struct FixtureDir(PathBuf);
impl FixtureDir {
    fn new() -> Self {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nodes-mixed-bake-roundtrip-{}-{id}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}
impl Drop for FixtureDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn mesh() -> Mesh {
    Mesh {
        vertices: vec![[0., 0., 0.], [2., 0., 0.], [0., 3., 0.], [0., 0., 4.]],
        triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    }
}

fn document() -> (Project, NodeId, NodeId, NodeId, NodeId) {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let live = graph.add(NodeKind::Add, [150., 0.]).unwrap();
    let fixed = graph.add(NodeKind::Add, [150., 130.]).unwrap();
    let downstream = graph.add(NodeKind::Add, [330., 130.]).unwrap();
    let shape = graph.add(NodeKind::Box, [10., 240.]).unwrap();

    graph
        .node_mut(source)
        .unwrap()
        .params
        .insert("value".into(), 7.);
    graph.node_mut(live).unwrap().params.insert("b".into(), 2.);
    graph
        .node_mut(downstream)
        .unwrap()
        .params
        .insert("b".into(), 5.);
    graph.connect(source, live, "a").unwrap();
    graph.connect(source, fixed, "a").unwrap();
    graph.connect(fixed, downstream, "a").unwrap();

    // Fixed node keeps a cut-wire provenance, while other branches stay live.
    graph
        .bake_node(fixed, &Tree::single(Value::Number(19.)))
        .unwrap();
    // Fixed geometric output is represented as a node value, NOT a normal CAD
    // scene object. Do not treat this as independent CAD object persistence.
    graph
        .bake_node(shape, &Tree::single(Value::Mesh(Arc::new(mesh()))))
        .unwrap();
    graph.node_mut(fixed).unwrap().name = "固定値_日本語".into();
    graph.node_mut(shape).unwrap().name = "固定メッシュ_日本語".into();

    let mut project = Project::new("混合グラフと固定形状", graph);
    project.pan = [45., -20.];
    project.zoom = 1.25;
    project.validate().unwrap();
    (project, source, fixed, downstream, shape)
}

fn evaluated(project: &Project, id: NodeId) -> Tree {
    Evaluator::default()
        .evaluate(&project.graph, &|| false)
        .outputs
        .remove(&id)
        .unwrap()
        .unwrap()
}

#[test]
fn supported_mixed_graph_and_fixed_shape_survive_two_real_file_reopens() {
    let dir = FixtureDir::new();
    let (original, source, fixed, downstream, shape) = document();
    let path = dir.file("混合作品 roundtrip.morph");
    let mut current = original.clone();
    for _ in 0..2 {
        persistence::save(&path, &current).unwrap();
        current = persistence::load(&path).unwrap();
        assert_eq!(current, original);
        assert_eq!(current.graph.node(fixed).unwrap().inputs.len(), 0);
        assert_eq!(
            current
                .graph
                .node(fixed)
                .unwrap()
                .baked
                .as_ref()
                .unwrap()
                .inputs["a"],
            source
        );
        assert_eq!(current.graph.node(downstream).unwrap().inputs["a"], fixed);
        assert_eq!(evaluated(&current, fixed), Tree::single(Value::Number(19.)));
        assert_eq!(
            evaluated(&current, downstream),
            Tree::single(Value::Number(24.))
        );
        assert_eq!(
            evaluated(&current, shape),
            Tree::single(Value::Mesh(Arc::new(mesh())))
        );
    }
    // The saved source must retain live references, not be implicitly unbaked.
    assert_eq!(current.graph.node(source).unwrap().baked, None);
}

#[test]
fn after_reopen_unbake_restores_only_the_cut_links_and_preserves_live_branch() {
    let dir = FixtureDir::new();
    let (original, source, fixed, downstream, shape) = document();
    let first = dir.file("before.morph");
    let second = dir.file("after.morph");
    persistence::save(&first, &original).unwrap();
    let mut reopened = persistence::load(&first).unwrap();
    reopened.graph.unbake_node(fixed).unwrap();
    assert_eq!(reopened.graph.node(fixed).unwrap().inputs["a"], source);
    assert!(reopened.graph.node(fixed).unwrap().baked.is_none());
    assert_eq!(reopened.graph.node(downstream).unwrap().inputs["a"], fixed);
    assert!(reopened.graph.node(shape).unwrap().baked.is_some());
    persistence::save(&second, &reopened).unwrap();
    let reloaded = persistence::load(&second).unwrap();
    assert_eq!(reloaded, reopened);
    assert_eq!(reloaded.graph.node(fixed).unwrap().inputs["a"], source);
    assert_eq!(
        evaluated(&reloaded, fixed),
        Tree::single(Value::Number(17.))
    );
    assert_eq!(
        evaluated(&reloaded, downstream),
        Tree::single(Value::Number(22.))
    );
    assert_eq!(
        evaluated(&reloaded, shape),
        Tree::single(Value::Mesh(Arc::new(mesh())))
    );
}

#[test]
fn unsupported_native_cad_scene_is_rejected_without_rewriting_existing_work() {
    let dir = FixtureDir::new();
    let (project, _, _, _, _) = document();
    let path = dir.file("unsupported-cad-scene.morph");
    persistence::save(&path, &project).unwrap();
    let baseline = fs::read(&path).unwrap();
    let mut unsupported: serde_json::Value = serde_json::from_slice(&baseline).unwrap();
    unsupported["cad_scene"] = serde_json::json!({
        "objects": [{
            "id": "cad-object-1",
            "source_node": 0,
            "layer": "通常CAD",
            "geometry": "mesh"
        }]
    });
    let foreign_bytes = serde_json::to_vec_pretty(&unsupported).unwrap();
    fs::write(&path, &foreign_bytes).unwrap();
    // A foreign CAD scene is not silently discarded as an apparent success.
    // Since #1134 `cad_scene` is a known field, so the foreign shape is
    // refused by the CAD scene schema.
    let error = persistence::load(&path).unwrap_err();
    assert!(
        error.contains("cad_scene")
            || error.contains("unknown field")
            || error.contains("invalid type"),
        "{error}"
    );
    assert_eq!(fs::read(&path).unwrap(), foreign_bytes);
    assert_ne!(fs::read(&path).unwrap(), baseline);
    // The original, supported document still round-trips independently.
    assert_eq!(persistence::decode_project(&baseline).unwrap(), project);
}
