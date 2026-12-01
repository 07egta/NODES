use nodes::engine::Evaluator;
use nodes::gh_params_mesh::run_item;
use nodes::model::{Graph, Mesh, NodeKind as K, Value};
use nodes::persistence::{Project, decode_project};
use std::sync::Arc;

#[test]
fn saved_shallow_triangles_keep_their_nonzero_slope() {
    let mut g = Graph::default();
    let mut cases = Vec::new();
    for height in [1e-7_f64, 1e-8_f64] {
        for reverse in [false, true] {
            let triangle = g.add(K::MeshTriangleFrom3, [0.; 2]).unwrap();
            let mut coords = [[0., 0., 0.], [10., 0., height], [0., 10., 0.]];
            if reverse {
                coords.swap(1, 2);
            }
            for (xyz, port) in coords.into_iter().zip(["a", "b", "c"]) {
                let point = g.add(K::Point, [0.; 2]).unwrap();
                for (key, value) in ["x", "y", "z"].into_iter().zip(xyz) {
                    g.node_mut(point).unwrap().params.insert(key.into(), value);
                }
                g.connect(point, triangle, port).unwrap();
            }
            let slope = g.add(K::MeshFaceSlope, [0.; 2]).unwrap();
            g.connect(triangle, slope, "mesh").unwrap();
            let angle = (height / 10.).atan().to_degrees();
            cases.push((slope, if reverse { 180. - angle } else { angle }));
        }
    }
    let saved = serde_json::to_vec(&Project::new("Face slope precision", g)).unwrap();
    let graph = decode_project(&saved).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    for (slope, expected) in cases {
        let measured = result.outputs[&slope].as_ref().unwrap().branches[&vec![0]][0]
            .number()
            .unwrap();
        assert!(
            (measured - expected).abs() < 1e-12,
            "{measured} != {expected}"
        );
    }
}

#[test]
fn ordinary_and_undefined_face_angles_keep_existing_behavior() {
    for (points, order, angle) in [
        ([[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]], [0, 1, 2], 0.),
        ([[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]], [0, 2, 1], 180.),
        ([[0., 0., 0.], [0., 1., 0.], [0., 0., 1.]], [0, 1, 2], 90.),
        ([[0., 0., 0.], [1., 0., 1.], [0., 1., 0.]], [0, 1, 2], 45.),
        ([[0., 0., 0.], [1., 0., 0.], [2., 0., 0.]], [0, 1, 2], 90.),
    ] {
        let mesh = Value::Mesh(Arc::new(Mesh {
            vertices: points.to_vec(),
            triangles: vec![order],
        }));
        let measured = run_item(K::MeshFaceSlope, &[&mesh], &|| false).unwrap()[0]
            .number()
            .unwrap();
        assert!((measured - angle).abs() < 1e-12);
    }
}
