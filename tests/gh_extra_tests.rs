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
        (K::SetWeave, "set_weave"),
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
