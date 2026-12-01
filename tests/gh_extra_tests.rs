//! Registry and graph checks for the nodes reworked from closed PRs #50, #7 and #9.
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, NodeId, NodeKind as K, Tree, Value};
use nodes::persistence;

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

fn check_error(output: &Evaluation) {
    let error = output.outputs[&4].as_ref().unwrap_err();
    assert!(error.contains("枝 {0;0}"), "{error}");
    assert!(error.contains("数値と点のみ"), "{error}");
}

fn check_value(output: &Evaluation, value: f64) {
    let tree = output.outputs[&4].as_ref().unwrap();
    let expected = vec![Value::Number(value)];
    assert_eq!(tree.branches.len(), 2);
    assert_eq!(tree.branches[&vec![0, 0]], expected);
    assert_eq!(tree.branches[&vec![0, 1]], expected);
}

#[test]
fn saved_disjoint_set_checks_both_branches_even_after_an_overlap() {
    let mut project =
        persistence::decode_project(include_bytes!("fixtures/disjoint-type-order.morph")).unwrap();
    let mut evaluator = Evaluator::default();
    let mut run = |p: &persistence::Project| {
        let reopened = persistence::decode_project(&serde_json::to_vec(p).unwrap()).unwrap();
        evaluator.evaluate(&reopened.graph, &|| false)
    };

    check_error(&run(&project));

    let set = project.graph.node_mut(4).unwrap();
    set.inputs.insert("a".into(), 3);
    set.inputs.insert("b".into(), 1);
    check_error(&run(&project));

    let concat = project.graph.node_mut(3).unwrap();
    concat.inputs.insert("a".into(), 2);
    concat.inputs.insert("b".into(), 1);
    check_error(&run(&project));

    let set = project.graph.node_mut(4).unwrap();
    set.inputs.insert("a".into(), 1);
    set.inputs.insert("b".into(), 1);
    check_value(&run(&project), 0.);

    let other = project.graph.node_mut(2).unwrap();
    other.kind = NodeKind::Number;
    other.params.clear();
    other.params.insert("value".into(), 10.);
    project
        .graph
        .node_mut(4)
        .unwrap()
        .inputs
        .insert("b".into(), 2);
    check_value(&run(&project), 1.);
}
