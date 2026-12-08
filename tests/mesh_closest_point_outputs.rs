//! Analytic, node-local fixtures for the correlated MeshClosest outputs.
use nodes::mesh_fabrication::{closest_point, mesh_closest_outputs, run_item};
use nodes::model::{Mesh, NodeKind, Value};
use std::sync::Arc;

const EPS: f64 = 1e-12;

fn no() -> bool {
    false
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= EPS,
        "expected {expected}, got {actual}"
    );
}

fn near_point(actual: [f64; 3], expected: [f64; 3]) {
    for (a, b) in actual.into_iter().zip(expected) {
        near(a, b);
    }
}

// The first face is deliberately far away: the returned index must be 1,
// not the index of a vertex, a compacted face, or a hit in a filtered list.
fn two_triangles() -> Mesh {
    Mesh {
        vertices: vec![
            [20., 0., 0.],
            [24., 0., 0.],
            [20., 4., 0.],
            [0., 0., 0.],
            [4., 0., 0.],
            [0., 4., 0.],
        ],
        triangles: vec![[0, 1, 2], [3, 4, 5]],
    }
}

fn check_hit(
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
    let hit = mesh_closest_outputs(&args, &no).unwrap();
    near_point(hit.point, point);
    assert_eq!(hit.face_index, face);
    near_point(hit.barycentric, weights);
    near(hit.barycentric.iter().sum(), 1.);
    near(hit.distance, distance);

    // Reconstruct the reported point from the actual original face.
    let vertices = mesh.triangles[hit.face_index].map(|i| mesh.vertices[i as usize]);
    let reconstructed = std::array::from_fn(|axis| {
        vertices
            .iter()
            .zip(hit.barycentric)
            .map(|(v, w)| v[axis] * w)
            .sum()
    });
    near_point(reconstructed, hit.point);
    near_point(closest_point(mesh, query, &no).unwrap(), hit.point);
    assert_eq!(
        run_item(NodeKind::MeshClosest, &args, &no).unwrap(),
        vec![Value::Point(hit.point)]
    );
}

#[test]
fn interior_and_on_surface() {
    let mesh = two_triangles();
    check_hit(&mesh, [1., 1., 3.], [1., 1., 0.], 1, [0.5, 0.25, 0.25], 3.);
    check_hit(&mesh, [1., 1., 0.], [1., 1., 0.], 1, [0.5, 0.25, 0.25], 0.);
}

#[test]
fn edge_and_vertex() {
    let mesh = two_triangles();
    check_hit(&mesh, [2., -3., 4.], [2., 0., 0.], 1, [0.5, 0.5, 0.], 5.);
    check_hit(
        &mesh,
        [3., 3., 0.],
        [2., 2., 0.],
        1,
        [0., 0.5, 0.5],
        2f64.sqrt(),
    );
    check_hit(&mesh, [-3., -4., 0.], [0., 0., 0.], 1, [1., 0., 0.], 5.);
}

#[test]
fn original_triangle_order_and_equal_distance() {
    let mut mesh = two_triangles();
    mesh.triangles[1] = [3, 5, 4];
    check_hit(&mesh, [2., 1., 3.], [2., 1., 0.], 1, [0.25, 0.25, 0.5], 3.);

    // Two coincident faces with different winding: first exact tie wins.
    mesh.triangles.insert(0, [3, 4, 5]);
    check_hit(&mesh, [2., 1., 3.], [2., 1., 0.], 0, [0.25, 0.5, 0.25], 3.);
}

#[test]
fn empty_and_degenerate_meshes_fail_atomically() {
    let mut no_faces = two_triangles();
    no_faces.triangles.clear();
    let mut mixed = two_triangles();
    mixed.triangles.push([3, 4, 4]);
    let invalid_index = Mesh {
        vertices: vec![[0., 0., 0.]],
        triangles: vec![[0, 1, 2]],
    };
    let collinear = Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [2., 0., 0.]],
        triangles: vec![[0, 1, 2]],
    };
    let query = Value::Point([1., 1., 3.]);
    for mesh in [Mesh::default(), no_faces, collinear, mixed, invalid_index] {
        assert!(closest_point(&mesh, [1., 1., 3.], &no).is_err());
        let mesh = Value::Mesh(Arc::new(mesh));
        assert!(mesh_closest_outputs(&[&mesh, &query], &no).is_err());
        assert!(run_item(NodeKind::MeshClosest, &[&mesh, &query], &no).is_err());
    }
}

#[test]
fn invalid_query_type_nonfinite_and_cancellation() {
    let mesh = Value::Mesh(Arc::new(two_triangles()));
    let valid = Value::Point([1., 1., 3.]);
    let invalid = Value::Point([f64::NAN, 1., 3.]);
    assert!(mesh_closest_outputs(&[&mesh], &no).is_err());
    assert!(mesh_closest_outputs(&[&mesh, &Value::Number(1.)], &no).is_err());
    assert!(mesh_closest_outputs(&[&mesh, &invalid], &no).is_err());
    assert!(mesh_closest_outputs(&[&valid, &valid], &no).is_err());
    assert!(mesh_closest_outputs(&[&mesh, &valid], &|| true).is_err());
}
