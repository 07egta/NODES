//! Graph-level acceptance tests for the bounded scientific adapters.
use nodes::{
    engine::Evaluator,
    model::{Graph, NodeKind as K, Value},
    persistence::Project,
};

#[test]
fn grid_registry_and_project_roundtrip() {
    let mut graph = Graph::default();
    let id = graph.add(K::ScientificAssemblyConnections, [0., 0.]).unwrap();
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
    let grid = graph.add(K::ScientificAssemblyConnections, [500., 0.]).unwrap();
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
        assert!(mesh_tree.branches.values().flatten().all(|v| matches!(v, Value::Mesh(_))));
    }
}
