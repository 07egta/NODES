use nodes::mesh_fabrication::{
    closest_point, closest_point_with_reference, run_item, run_mesh_closest_item,
};
use nodes::model::{Mesh, NodeKind, Value};
use std::sync::Arc;

const TOL: f64 = 1e-12;

fn no() -> bool {
    false
}

fn triangle() -> Mesh {
    Mesh {
        vertices: vec![[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]],
        triangles: vec![[0, 1, 2]],
    }
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= TOL,
        "expected {expected}, got {actual}"
    );
}

fn near_point(actual: [f64; 3], expected: [f64; 3]) {
    for (actual, expected) in actual.into_iter().zip(expected) {
        near(actual, expected);
    }
}

fn check(
    mesh: &Mesh,
    query: [f64; 3],
    point: [f64; 3],
    face: usize,
    weights: [f64; 3],
    distance: f64,
) {
    let mesh_value = Value::Mesh(Arc::new(mesh.clone()));
    let query_value = Value::Point(query);
    let args = [&mesh_value, &query_value];
    let hit = run_mesh_closest_item(&args, &no).unwrap();
    near_point(hit.point, point);
    assert_eq!(hit.face_index, face);
    near_point(hit.barycentric, weights);
    near(hit.distance, distance);
    near(hit.barycentric.iter().sum(), 1.);
    let corners = mesh.triangles[hit.face_index].map(|i| mesh.vertices[i as usize]);
    let reconstructed = std::array::from_fn(|axis| {
        corners
            .iter()
            .zip(hit.barycentric)
            .map(|(corner, weight)| corner[axis] * weight)
            .sum()
    });
    near_point(reconstructed, point);
    assert_eq!(closest_point_with_reference(mesh, query, &no).unwrap(), hit);
    assert_eq!(closest_point(mesh, query, &no).unwrap(), hit.point);
    assert_eq!(
        run_item(NodeKind::MeshClosest, &args, &no).unwrap(),
        vec![Value::Point(hit.point)]
    );
}

#[test]
fn interior_edge_vertex_and_on_surface() {
    let m = triangle();
    check(
        &m,
        [0.5, 0.5, 3.],
        [0.5,
        0.5,
        0.],
        0,
        [0.5,
        0.25,
        0.25],
        3.,
    );
    check(
        &m,
        [1., -2., 0.],
        [1.,
        0.,
        0.],
        0,
        [0.5,
        0.5,
        0.],
        2.,
    );
    check(
        &m,
        [2., 2., 1.],
        [1.,
        1.,
        0.],
        0,
        [0.,
        0.5,
        0.5],
        3f64.sqrt(),
    );
    check(
        &m,
        [-1., -2., -2.],
        [0.,
        0.,
        0.],
        0,
        [1.,
        0.,
        0.],
        3.,
    );
    check(
        &m,
        [0.5, 0.5, 0.],
        [0.5,
        0.5,
        0.],
        0,
        [0.5,
        0.25,
        0.25],
        0.,
    );
}

#[test]
fn face_index_is_original_and_weights_follow_winding() {
    let mut m = triangle();
    m.vertices.extend([[10., 0., 0.], [12., 0., 0.], [10., 2., 0.]]);
    m.triangles = vec![[3, 4, 5], [0, 2, 1]];
    check(
        &m,
        [0.5, 1., 2.],
        [0.5,
        1.,
        0.],
        1,
        [0.25,
        0.5,
        0.25],
        2.,
    );
    check(
        &m,
        [10.5, 0.5, -1.],
        [10.5,
        0.5,
        0.],
        0,
        [0.5,
        0.25,
        0.25],
        1.,
    );
}

#[test]
fn equal_distance_keeps_first_face_and_corresponding_weights() {
    let mut m = triangle();
    m.vertices.push([2., 2., 0.]);
    m.triangles.push([1, 3, 2]);
    check(
        &m,
        [1., 1., 4.],
        [1.,
        1.,
        0.],
        0,
        [0.,
        0.5,
        0.5],
        4.,
    );
    m.triangles.swap(0, 1);
    check(
        &m,
        [1., 1., 4.],
        [1.,
        1.,
        0.],
        0,
        [0.5,
        0.,
        0.5],
        4.,
    );
}

fn assert_rejected(m: Mesh) {
    let query = [0.5, 0.5, 1.];
    assert!(closest_point(&m, query, &no).is_err());
    assert!(closest_point_with_reference(&m, query, &no).is_err());
    let mesh = Value::Mesh(Arc::new(m));
    let point = Value::Point(query);
    let args = [&mesh, &point];
    assert!(run_mesh_closest_item(&args, &no).is_err());
    assert!(run_item(NodeKind::MeshClosest, &args, &no).is_err());
}

#[test]
fn empty_and_degenerate_meshes_keep_atomic_error_policy() {
    assert_rejected(Mesh::default());
    assert_rejected(Mesh {
        triangles: vec![],
        ..triangle()
    });
    assert_rejected(Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [2., 0., 0.]],
        triangles: vec![[0, 1, 2]],
    });
    let mut m = triangle();
    m.triangles.push([0, 0, 1]);
    assert_rejected(m);
    assert_rejected(Mesh {
        triangles: vec![[0, 1, 9]],
        ..triangle()
    });
}

#[test]
fn malformed_query_and_cancellation_do_not_publish_partial_hits() {
    let m = triangle();
    let mesh = Value::Mesh(Arc::new(m.clone()));
    let invalid = Value::Point([f64::NAN, 0., 0.]);
    let wrong_type = Value::Number(1.);
    let point = Value::Point([0.5, 0.5, 1.]);
    for args in [[&mesh, &invalid], [&mesh, &wrong_type], [&wrong_type, &point]] {
        assert!(run_mesh_closest_item(&args, &no).is_err());
        assert!(run_item(NodeKind::MeshClosest, &args, &no).is_err());
    }
    assert!(run_mesh_closest_item(&[&mesh], &no).is_err());
    assert!(closest_point_with_reference(&m, [0.5, 0.5, 1.], &|| true).is_err());
    assert!(run_mesh_closest_item(&[&mesh, &point], &|| true).is_err());
}
