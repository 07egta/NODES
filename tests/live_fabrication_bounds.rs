use nodes::engine::Evaluator;
use nodes::mesh_fabrication::run_item as run;
use nodes::model::{Graph, Mesh, NodeId, NodeKind as K, Value};
use nodes::persistence::{Project, decode_project};
use std::sync::Arc;

fn node(graph: &mut Graph, kind: K) -> NodeId {
    graph.add(kind, [0.; 2]).unwrap()
}

fn triangle(graph: &mut Graph, points: [[f64; 3]; 3]) -> NodeId {
    let triangle = node(graph, K::MeshTriangleFrom3);
    for (xyz, port) in points.into_iter().zip(["a", "b", "c"]) {
        let id = node(graph, K::Point);
        for (key, val) in ["x", "y", "z"].into_iter().zip(xyz) {
            graph.node_mut(id).unwrap().params.insert(key.into(), val);
        }
        graph.connect(id, triangle, port).unwrap();
    }
    triangle
}

#[test]
fn saved_deleted_face_does_not_change_bed_fit_or_placement() {
    let mut graph = Graph::default();
    let a = triangle(&mut graph, [[0., 0., 1.], [10., 0., 1.], [0., 10., 1.]]);
    let b = triangle(
        &mut graph,
        [[50., 0., -30.], [60., 0., -30.], [50., 10., -30.]],
    );
    let list = node(&mut graph, K::MergeTree);
    graph.connect(a, list, "a").unwrap();
    graph.connect(b, list, "b").unwrap();
    let mesh = node(&mut graph, K::Merge);
    graph.connect(list, mesh, "geometry").unwrap();
    let delete = node(&mut graph, K::MeshDeleteFace);
    graph
        .node_mut(delete)
        .unwrap()
        .params
        .insert("index".into(), 1.);
    graph.connect(mesh, delete, "mesh").unwrap();

    let fit = node(&mut graph, K::MeshBedFit);
    graph.connect(delete, fit, "mesh").unwrap();
    for key in ["bed_x", "bed_y", "bed_z"] {
        graph.node_mut(fit).unwrap().params.insert(key.into(), 20.);
    }
    let place = node(&mut graph, K::MeshOnBed);
    graph.connect(delete, place, "mesh").unwrap();
    let dimensions = node(&mut graph, K::MeshDimensions);
    graph.connect(delete, dimensions, "mesh").unwrap();

    let encoded = serde_json::to_vec(&Project::new("Face bounds QA", graph)).unwrap();
    let g = decode_project(&encoded).unwrap().graph;
    let res = Evaluator::default().evaluate(&g, &|| false);
    let at = |id| &res.outputs[&id].as_ref().unwrap().branches[&vec![0]];
    assert_eq!(at(fit), &[0., 0., 0., 1.].map(Value::Number));
    let Value::Mesh(placed) = &at(place)[0] else {
        panic!("expected placed mesh");
    };
    assert_eq!(placed.vertices.len(), 6);
    assert_eq!(placed.triangles, [[0, 1, 2]]);
    assert_eq!(
        placed.triangles[0].map(|i| placed.vertices[i as usize]),
        [[-5., -5., 0.], [5., -5., 0.], [-5., 5., 0.]]
    );
    assert_eq!(at(dimensions), &[Value::Point([60., 10., 31.])]);
}

#[test]
fn point_storage_alone_is_not_fabrication_geometry() {
    let m = Value::Mesh(Arc::new(Mesh {
        vertices: vec![[0., 0., 0.], [10., 10., 10.]],
        triangles: Vec::new(),
    }));
    assert!(run(K::MeshOnBed, &[&m], &|| false).is_err());
    let args = [
        &m,
        &Value::Number(0.),
        &Value::Number(20.),
        &Value::Number(20.),
        &Value::Number(20.),
    ];
    assert!(run(K::MeshBedFit, &args, &|| false).is_err());
    assert_eq!(
        run(K::MeshDimensions, &[&m], &|| false).unwrap(),
        [Value::Point([10.; 3])]
    );
}
