//! Registry and graph checks for the nodes reworked from closed PRs #50, #7 and #9.
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind as K, Tree, Value};

fn add(graph: &mut Graph, kind: K) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn set(graph: &mut Graph, id: NodeId, key: &str, value: f64) {
    graph.node_mut(id).unwrap().params.insert(key.into(), value);
}

fn values(tree: &Tree) -> Vec<Value> {
    tree.branches.values().flatten().cloned().collect()
}

#[test]
fn ids_are_snake_case_and_registered() {
    for (kind, id) in [
        (K::PointBarycentric, "point_barycentric"),
        (K::BoxArray, "box_array"),
        (K::CurveCircleCircleXy, "curve_circle_circle_xy"),
        (K::MeshDeleteFaces, "mesh_delete_faces"),
        (K::MeshQuad, "mesh_quad"),
    ] {
        assert_eq!(serde_json::to_string(&kind).unwrap(), format!("\"{id}\""));
        assert!(K::all().contains(&kind));
        assert!(!kind.spec().description.is_empty());
    }
}

#[test]
fn quad_mesh_then_vertex_normals_in_a_graph() {
    let mut graph = Graph::default();
    let corners: Vec<NodeId> = (0..4).map(|_| add(&mut graph, K::Point)).collect();
    let quad = add(&mut graph, K::MeshQuad);
    for (k, (id, xy)) in corners
        .iter()
        .zip([[0., 0.], [4., 0.], [4., 4.], [0., 4.]])
        .enumerate()
    {
        set(&mut graph, *id, "x", xy[0]);
        set(&mut graph, *id, "y", xy[1]);
        set(&mut graph, *id, "z", 0.);
        graph.connect(*id, quad, ["a", "b", "c", "d"][k]).unwrap();
    }
    let normals = add(&mut graph, K::MeshVertexNormals);
    graph.connect(quad, normals, "mesh").unwrap();
    let result = Evaluator::default().evaluate(&graph, &|| false);
    let out = values(result.outputs[&normals].as_ref().unwrap());
    assert_eq!(out.len(), 4);
    assert!(out.iter().all(|v| *v == Value::Point([0., 0., 1.])));
}

// Regression: Sift rejects fractional branch labels in a saved graph without changing integer branches.
mod sift_integer_branches {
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
}
