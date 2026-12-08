//! Analytic node-local Mesh Closest Point contracts; no Rhino runtime required.
use nodes::mesh_fabrication::{closest_point, run_closest_outputs, run_item};
use nodes::model::{DataType, Mesh, NodeKind, Value};
use std::sync::Arc;

const EPS: f64 = 1e-12;

fn mesh(vertices: Vec<[f64; 3]>, triangles: Vec<[u32; 3]>) -> Value {
    Value::Mesh(Arc::new(Mesh {
        vertices,
        triangles,
    }))
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() <= EPS, "{a} != {b}");
}

fn point_near(a: [f64; 3], b: [f64; 3]) {
    for (x, y) in a.into_iter().zip(b) {
        near(x, y);
    }
}

fn check(
    m: &Value,
    query: [f64; 3],
    point: [f64; 3],
    index: usize,
    distance: f64,
    weights: [f64; 3],
) {
    let p = Value::Point(query);
    let args = [m, &p];
    let hit = run_closest_outputs(&args, &|| false).unwrap();
    point_near(hit.point, point);
    assert_eq!(hit.face_index, index);
    near(hit.distance, distance);
    let actual_weights = hit.barycentric.expect("well-conditioned triangle");
    point_near(actual_weights, weights);
    near(actual_weights.iter().sum(), 1.);
    let Value::Mesh(raw) = m else {
        panic!("expected mesh");
    };
    let vertices = raw.triangles[hit.face_index].map(|i| raw.vertices[i as usize]);
    let reconstructed = std::array::from_fn(|axis| {
        (0..3).map(|i| actual_weights[i] * vertices[i][axis]).sum()
    });
    point_near(reconstructed, hit.point);
    point_near(closest_point(raw, query, &|| false).unwrap(), hit.point);
    assert_eq!(
        run_item(NodeKind::MeshClosest, &args, &|| false).unwrap(),
        vec![Value::Point(hit.point)]
    );
}

#[test]
fn face_interior_keeps_original_face_index_and_distance() {
    let m = mesh(
        vec![
            [0., 0., 0.],
            [2., 0., 0.],
            [0., 2., 0.],
            [10., 0., 0.],
            [12., 0., 0.],
            [10., 2., 0.],
        ],
        vec![[0, 1, 2], [3, 4, 5]],
    );
    check(
        &m,
        [10.5, 1., 3.],
        [10.5, 1., 0.],
        1,
        3.,
        [0.25, 0.25, 0.5],
    );
    check(
        &m,
        [0.25, 0.25, 0.],
        [0.25, 0.25, 0.],
        0,
        0.,
        [0.75, 0.125, 0.125],
    );
}

#[test]
fn edge_and_vertex_clamp_with_unsigned_distance() {
    let m = mesh(
        vec![[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]],
        vec![[0, 1, 2]],
    );
    check(
        &m,
        [1., -3., -4.],
        [1., 0., 0.],
        0,
        5.,
        [0.5, 0.5, 0.],
    );
    check(
        &m,
        [-3., -4., 12.],
        [0., 0., 0.],
        0,
        13.,
        [1., 0., 0.],
    );
}

#[test]
fn shared_edge_and_vertex_ties_keep_first_face() {
    let m = mesh(
        vec![[0., 0., 0.], [2., 0., 0.], [0., 2., 0.], [2., 2., 0.]],
        vec![[0, 1, 2], [1, 3, 2]],
    );
    check(
        &m,
        [1., 1., 3.],
        [1., 1., 0.],
        0,
        3.,
        [0., 0.5, 0.5],
    );
    check(
        &m,
        [2., 0., 2.],
        [2., 0., 0.],
        0,
        2.,
        [0., 1., 0.],
    );
}

#[test]
fn empty_and_degenerate_meshes_never_publish_partial_hits() {
    for m in [
        mesh(vec![], vec![]),
        mesh(vec![[0., 0., 0.]], vec![]),
        mesh(
            vec![[0., 0., 0.], [1., 0., 0.], [2., 0., 0.]],
            vec![[0, 1, 2]],
        ),
        mesh(
            vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            vec![[0, 1, 2], [0, 0, 1]],
        ),
        mesh(vec![[0., 0., 0.]], vec![[0, 1, 2]]),
    ] {
        let query = [0., 0., 1.];
        let p = Value::Point(query);
        let args = [&m, &p];
        assert!(run_closest_outputs(&args, &|| false).is_err());
        assert!(run_item(NodeKind::MeshClosest, &args, &|| false).is_err());
        let Value::Mesh(raw) = &m else {
            unreachable!();
        };
        assert!(closest_point(raw, query, &|| false).is_err());
    }
}

#[test]
fn invalid_query_and_cancellation_are_errors_and_legacy_type_is_unchanged() {
    let m = mesh(
        vec![[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]],
        vec![[0, 1, 2]],
    );
    for query in [[f64::NAN, 0., 0.], [f64::INFINITY, 0., 0.], [1e10, 0., 0.]] {
        let p = Value::Point(query);
        assert!(run_closest_outputs(&[&m, &p], &|| false).is_err());
    }
    assert!(run_closest_outputs(&[&m], &|| false).is_err());
    assert!(run_closest_outputs(&[&m, &Value::Number(1.)], &|| false).is_err());
    assert!(run_closest_outputs(&[&m, &Value::Point([0.; 3])], &|| true).is_err());
    assert_eq!(NodeKind::MeshClosest.spec().output, DataType::Point);
}
