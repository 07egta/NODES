use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind, Value};
use nodes::persistence::{self, Project};

#[test]
fn saved_sift_rejects_fractional_labels_without_changing_integer_branches() {
    let mut graph = Graph::default();
    let items = graph.add(NodeKind::Series, [0., 0.]).unwrap();
    let labels = graph.add(NodeKind::Series, [0., 100.]).unwrap();
    let data = graph.add(NodeKind::Graft, [180., 0.]).unwrap();
    let pattern = graph.add(NodeKind::Graft, [180., 100.]).unwrap();
    let sift = graph.add(NodeKind::SetSift, [360., 0.]).unwrap();
    for (id, start, step) in [(items, 10., 10.), (labels, 0.25, 1.)] {
        graph.node_mut(id).unwrap().params.extend([
            ("start".into(), start),
            ("step".into(), step),
            ("count".into(), 2.),
        ]);
    }
    graph.connect(items, data, "geometry").unwrap();
    graph.connect(labels, pattern, "geometry").unwrap();
    graph.connect(data, sift, "list").unwrap();
    graph.connect(pattern, sift, "pattern").unwrap();

    let folder = std::env::temp_dir().join(format!("nodes-sift-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    let path = folder.join("枝の仕分け.morph");
    let check = |g| {
        persistence::save(&path, &Project::new("枝の仕分け", g)).unwrap();
        Evaluator::default().evaluate(&persistence::load(&path).unwrap().graph, &|| false)
    };

    let bad = check(graph.clone());
    graph
        .node_mut(labels)
        .unwrap()
        .params
        .insert("start".into(), 0.);
    let good = check(graph);
    std::fs::remove_dir_all(folder).unwrap();

    let valid = good.outputs[&sift].as_ref().unwrap();
    assert_eq!(valid.branches.len(), 2);
    assert_eq!(valid.branches[&vec![0, 0]], vec![Value::Number(10.)]);
    assert!(valid.branches[&vec![0, 1]].is_empty());
    let invalid = bad.outputs[&sift].as_ref().unwrap_err();
    assert!(invalid.contains("整数"), "{invalid}");
}
