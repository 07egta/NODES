use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind, Value};
use nodes::persistence::{self, Project};

#[test]
fn saved_tree_branch_and_item_do_not_implicitly_concatenate_path_branches() {
    let mut graph = Graph::default();
    let series = graph.add(NodeKind::Series, [0., 0.]).unwrap();
    let source = graph.add(NodeKind::Graft, [120., 0.]).unwrap();
    let sequence = graph.add(NodeKind::Series, [0., 100.]).unwrap();
    let fragments = graph.add(NodeKind::Graft, [120., 100.]).unwrap();
    let flatten = graph.add(NodeKind::Flatten, [240., 100.]).unwrap();
    let branch = graph.add(NodeKind::TreeBranch, [360., 0.]).unwrap();
    let item = graph.add(NodeKind::TreeItem, [360., 100.]).unwrap();
    for (id, start, step) in [(series, 10., 10.), (sequence, 0., 1.)] {
        graph.node_mut(id).unwrap().params.extend([
            ("start".into(), start),
            ("step".into(), step),
            ("count".into(), 2.),
        ]);
    }
    graph.connect(series, source, "geometry").unwrap();
    graph.connect(sequence, fragments, "geometry").unwrap();
    graph.connect(fragments, flatten, "geometry").unwrap();
    for target in [branch, item] {
        graph.connect(source, target, "tree").unwrap();
        graph.connect(fragments, target, "path").unwrap();
    }

    let folder = std::env::temp_dir().join(format!("nodes-tree-path-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    let path = folder.join("意図したパス.morph");
    let evaluate = |g| {
        persistence::save(&path, &Project::new("意図したパス", g)).unwrap();
        Evaluator::default().evaluate(&persistence::load(&path).unwrap().graph, &|| false)
    };
    let ambiguous = evaluate(graph.clone());
    for target in [branch, item] {
        graph.connect(flatten, target, "path").unwrap();
    }
    let explicit = evaluate(graph);
    std::fs::remove_dir_all(folder).unwrap();

    for target in [branch, item] {
        let valid = explicit.outputs[&target].as_ref().unwrap();
        assert_eq!(valid.branches.len(), 1);
        assert_eq!(valid.branches[&vec![0, 1]], vec![Value::Number(20.)]);
        let invalid = ambiguous.outputs[&target].as_ref().unwrap_err();
        assert!(invalid.contains("フラット化"), "{invalid}");
    }
}
