//! Graph-level acceptance tests for the bounded scientific adapters.
use nodes::{
    engine::Evaluator,
    model::{Graph, NodeKind as K, Value},
    persistence::Project,
};

#[test]
fn grid_registry_and_project_roundtrip() {
    let mut graph = Graph::default();
    let id = graph
        .add(K::ScientificAssemblyConnections, [0., 0.])
        .unwrap();
    graph.validate().unwrap();
    let project = Project::new("grid", graph);
    let serialized = serde_json::to_string(&project).unwrap();
    let restored: Project = serde_json::from_str(&serialized).unwrap();
    assert_eq!(restored, project);
    let evaluated = Evaluator::default().evaluate(&restored.graph, &|| false);
    let values = &evaluated.outputs[&id].as_ref().unwrap().branches[&vec![0]];
    assert_eq!(
        values,
        &[1., 2., 0., 1., 3., 1., 2., 4., 1., 3., 4., 0.].map(Value::Number)
    );
}

#[test]
fn scientific_scalar_settings_preserve_grafted_paths() {
    let mut graph = Graph::default();
    let range = graph.add(K::GhRange, [0., 0.]).unwrap();
    let params = &mut graph.node_mut(range).unwrap().params;
    params.insert("start".into(), 1.);
    params.insert("end".into(), 2.);
    params.insert("steps".into(), 1.);
    let graft = graph.add(K::Graft, [250., 0.]).unwrap();
    let grid = graph
        .add(K::ScientificAssemblyConnections, [500., 0.])
        .unwrap();
    graph.connect(range, graft, "geometry").unwrap();
    graph.connect(graft, grid, "nx").unwrap();
    graph.validate().unwrap();
    let result = Evaluator::default().evaluate(&graph, &|| false);
    let tree = result.outputs[&grid].as_ref().unwrap();
    assert_eq!(tree.branches.len(), 2);
    assert_eq!(tree.branches[&vec![0, 0]].len(), 3);
    assert_eq!(tree.branches[&vec![0, 1]].len(), 12);
}

#[test]
fn representative_projects_load_and_evaluate() {
    for input in [
        include_str!("../examples/scientific/assembly-tenons.morph"),
        include_str!("../examples/scientific/image-heightfield.morph"),
    ] {
        let project: Project = serde_json::from_str(input).unwrap();
        project.graph.validate().unwrap();
        let result = Evaluator::default().evaluate(&project.graph, &|| false);
        for output in result.outputs.values() {
            assert!(output.is_ok(), "{output:?}");
        }
        let mesh_tree = result.outputs[&1].as_ref().unwrap();
        assert!(mesh_tree.item_count() > 0);
        assert!(
            mesh_tree
                .branches
                .values()
                .flatten()
                .all(|v| matches!(v, Value::Mesh(_)))
        );
    }
}

#[test]
fn image_heightfield_project_exports_and_rereads_closed_stl() {
    use nodes::{import, model::Tree, persistence, stl_export};
    use std::{fs, sync::Arc};

    let project: Project = serde_json::from_str(include_str!(
        "../examples/scientific/image-heightfield.morph"
    ))
    .unwrap();
    let result = Evaluator::default().evaluate(&project.graph, &|| false);
    let tree = result.outputs[&1].as_ref().unwrap();
    let (meshes, skipped) = stl_export::gather_meshes(std::slice::from_ref(tree)).unwrap();
    assert_eq!((meshes.len(), skipped), (1, 0));
    let path = std::env::temp_dir().join(format!(
        "nodes-science-heightfield-{}-{}.stl",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }
    let _cleanup = Cleanup(path.clone());
    let written =
        stl_export::write_bodies(stl_export::OutputFormat::StlBinary, &path, &meshes, false)
            .unwrap();
    assert_eq!(written.triangles, 12);
    let imported = import::parse_stl(&fs::read(&path).unwrap(), &|| false).unwrap();
    let report = persistence::mesh_stats(&[Tree::single(Value::Mesh(Arc::new(imported)))]).unwrap();
    assert!(report.is_closed());
    // The four heights are 2, 11/3, 16/3, 7, lying on a plane.
    // A 10x10 square under that plane has mean height 4.5 and volume 450.
    assert!((report.signed_volume_mm3 - 450.).abs() < 1e-3);
}
