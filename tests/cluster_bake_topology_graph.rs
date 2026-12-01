use nodes::cluster;
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind as K, Tree, Value};
use nodes::persistence::{self, Project};

fn grouped() -> (Graph, NodeId, NodeId) {
    let mut g = Graph::default();
    let source = g.add(K::Series, [0., 0.]).unwrap();
    g.node_mut(source).unwrap().params.extend([
        ("count".into(), 2.),
        ("start".into(), 10.),
        ("step".into(), 10.),
    ]);
    let graft = g.add(K::Graft, [200., 0.]).unwrap();
    let reverse = g.add(K::ReverseList, [400., 0.]).unwrap();
    g.connect(source, graft, "geometry").unwrap();
    g.connect(graft, reverse, "list").unwrap();
    let instance = cluster::group_nodes(&mut g, &[graft, reverse], "枝ごと").unwrap();
    (g, source, instance)
}

fn output(g: &Graph, id: NodeId) -> Result<Tree, String> {
    let mut evaluator = Evaluator::default();
    evaluator
        .evaluate(g, &|| false)
        .outputs
        .remove(&id)
        .unwrap()
}

#[test]
fn saved_top_level_cluster_keeps_its_data_tree_after_bake() {
    let (mut g, source, instance) = grouped();
    let before = output(&g, instance).unwrap();
    assert_eq!(
        before.branches,
        [
            (vec![0, 0], vec![Value::Number(10.)]),
            (vec![0, 1], vec![Value::Number(20.)])
        ]
        .into()
    );
    g.bake_node(instance, &before).unwrap();
    assert!(g.node(instance).unwrap().inputs.is_empty());

    g.node_mut(source)
        .unwrap()
        .params
        .insert("start".into(), 100.);
    let document = Project::new("固定したまとめノード", g);
    let bytes = serde_json::to_vec(&document).unwrap();
    let mut reopened = persistence::decode_project(&bytes).unwrap();
    assert_eq!(output(&reopened.graph, instance), Ok(before));

    reopened.graph.unbake_node(instance).unwrap();
    assert_eq!(
        output(&reopened.graph, instance).unwrap().branches,
        [
            (vec![0, 0], vec![Value::Number(100.)]),
            (vec![0, 1], vec![Value::Number(110.)])
        ]
        .into()
    );
}
