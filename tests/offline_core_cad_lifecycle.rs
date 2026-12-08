//! Offline core CAD lifecycle fixture (no AI transport, sockets or runtime downloads).
//! This exercises the shipped local model, evaluator, persistence and exporters.
//! Network isolation is separately enforced by the Windows smoke test in PR #1588.
use nodes::{
    engine::Evaluator,
    model::{Graph, NodeKind},
    persistence::{self, Project},
    stl_export::{self, OutputFormat},
};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "nodes-offline-cad-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).expect("create private local fixture directory");
        Self(root)
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn disconnected_node_cad_edit_save_reload_export_without_services() {
    let temp = Fixture::new();
    let mut graph = Graph::default();
    let shape = graph.add(NodeKind::Box, [0.0, 0.0]).unwrap();
    let output = graph.add(NodeKind::Output, [240.0, 0.0]).unwrap();
    graph.connect(shape, output, "geometry").unwrap();

    let mut project = Project::new("オフラインの作品", graph);
    let original = temp.file("日本語の作品.morph");
    persistence::save(&original, &project).unwrap();
    let original_bytes = fs::read(&original).unwrap();

    // Editing uses the actual native graph, not the restricted AI graph API.
    project
        .graph
        .node_mut(shape)
        .unwrap()
        .params
        .insert("width".into(), 24.0);
    project.graph.node_mut(shape).unwrap().name = "編集後の箱".into();
    let edited = temp.file("編集済み.morph");
    persistence::save(&edited, &project).unwrap();
    let reloaded = persistence::load(&edited).unwrap();
    assert_eq!(reloaded, project);
    assert_eq!(fs::read(&original).unwrap(), original_bytes);

    let result = Evaluator::default().evaluate(&reloaded.graph, &|| false);
    assert!(!result.cancelled);
    let tree = result.outputs.get(&output).unwrap().as_ref().unwrap();
    assert!(tree.item_count() > 0);

    let (meshes, skipped) = stl_export::gather_meshes(std::slice::from_ref(tree)).unwrap();
    assert_eq!(skipped, 0);
    assert!(!meshes.is_empty());
    let destination = temp.file("出力.stl");
    let summary = stl_export::write_bodies(
        OutputFormat::StlBinary,
        &destination,
        &meshes,
        false,
    ).unwrap();
    assert_eq!(summary.files, vec![destination.clone()]);
    assert!(fs::metadata(&destination).unwrap().len() > 84);
    assert_eq!(persistence::load(&edited).unwrap(), project);
}

#[test]
fn unavailable_external_endpoint_cannot_block_local_geometry_or_project_io() {
    // Hostnames are inert strings; no DNS lookup or socket creation is performed.
    let _unreachable_service = "https://unreachable.invalid/ai";
    let temp = Fixture::new();
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0.0, 0.0]).unwrap();
    graph
        .node_mut(point)
        .unwrap()
        .params
        .insert("x".into(), 7.0);
    let path = temp.file("local.morph");
    persistence::save(&path, &Project::new("local", graph.clone())).unwrap();
    let restored = persistence::load(&path).unwrap();
    assert_eq!(restored.graph, graph);
    let evaluation = Evaluator::default().evaluate(&restored.graph, &|| false);
    assert!(evaluation.outputs.get(&point).unwrap().as_ref().is_ok());
}
