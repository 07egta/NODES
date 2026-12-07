//! Independent analytic Deconstruct Mesh contract probes.
//! The source fixtures retain GH-style face/colour/normal data separately from
//! the deliberately lossy triangle-only NODES input. This is not a GH runtime oracle.
use nodes::gh_params_mesh;
use nodes::mesh_fabrication;
use nodes::model::{DataType, Mesh, NodeKind as K, Value};
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize)]
struct Case {
    name: String,
    vertices: Vec<[f64; 3]>,
    source_faces_abcd: Vec<[u32; 4]>,
    source_colours_rgb: Option<Vec<[u8; 3]>>,
    source_vertex_normals: Option<Vec<[f64; 3]>>,
    native_triangles: Vec<[u32; 3]>,
    expected_native_face_indices: Vec<f64>,
    expected_native_vertex_normals: Vec<[f64; 3]>,
    expected_native_face_normals: Vec<[f64; 3]>,
}

fn cases() -> Vec<Case> {
    serde_json::from_str(include_str!("fixtures/deconstruct_mesh_contract.json")).unwrap()
}

fn input(case: &Case) -> Value {
    Value::Mesh(Arc::new(Mesh {
        vertices: case.vertices.clone(),
        triangles: case.native_triangles.clone(),
    }))
}

fn legacy(kind: K, mesh: &Value) -> Vec<Value> {
    if kind == K::MeshVertexNormals {
        gh_params_mesh::run_item(kind, &[mesh], &|| false).unwrap()
    } else {
        mesh_fabrication::run_item(kind, &[mesh], &|| false).unwrap()
    }
}

fn assert_vectors(actual: &[Value], expected: &[[f64; 3]], name: &str) {
    assert_eq!(actual.len(), expected.len(), "{name}: count");
    for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
        let Value::Point(actual) = actual else {
            panic!("{name}: unexpected value type at {index}");
        };
        for axis in 0..3 {
            assert!(
                (actual[axis] - expected[axis]).abs() <= 1e-12,
                "{name}: index {index} axis {axis}: {actual:?} != {expected:?}"
            );
        }
    }
}

#[test]
fn native_vertices_and_face_indices_keep_authored_order() {
    for case in cases() {
        let mesh = input(&case);
        let expected: Vec<_> = case.vertices.iter().copied().map(Value::Point).collect();
        assert_eq!(legacy(K::MeshVertices, &mesh), expected, "{}", case.name);
        let expected: Vec<_> = case
            .expected_native_face_indices
            .iter()
            .copied()
            .map(Value::Number)
            .collect();
        assert_eq!(legacy(K::MeshFaces, &mesh), expected, "{}", case.name);
    }
}

#[test]
fn native_vertex_normals_are_not_face_normals() {
    for case in cases() {
        let mesh = input(&case);
        assert_vectors(
            &legacy(K::MeshVertexNormals, &mesh),
            &case.expected_native_vertex_normals,
            &case.name,
        );
        assert_vectors(
            &legacy(K::MeshNormals, &mesh),
            &case.expected_native_face_normals,
            &case.name,
        );
    }
}

#[test]
fn quad_and_attributes_are_explicitly_lossy_at_the_native_boundary() {
    let case = cases()
        .into_iter()
        .find(|case| case.name == "coloured_quad_with_stored_normals")
        .unwrap();
    let mesh = input(&case);
    // A single four-corner source face must not be advertised as two GH faces.
    assert_eq!(case.source_faces_abcd, vec![[0, 1, 2, 3]]);
    assert_eq!(
        legacy(K::MeshFaces, &mesh),
        vec![
            Value::Number(0.),
            Value::Number(1.),
            Value::Number(2.),
            Value::Number(0.),
            Value::Number(2.),
            Value::Number(3.),
        ]
    );
    // These are source attributes, not fields on model::Mesh.
    assert_eq!(
        case.source_colours_rgb.as_deref(),
        Some([[255, 0, 0], [0, 255, 0], [0, 0, 255], [23, 45, 67]].as_slice())
    );
    let stored = case.source_vertex_normals.as_deref().unwrap();
    let reconstructed = legacy(K::MeshVertexNormals, &mesh);
    assert_vectors(&reconstructed, &[[0., 0., 1.]; 4], &case.name);
    let stored: Vec<_> = stored.iter().copied().map(Value::Point).collect();
    assert_ne!(reconstructed, stored);
}

#[test]
fn absent_normals_and_empty_mesh_have_distinct_native_results() {
    let fixtures = cases();
    let missing = fixtures
        .iter()
        .find(|case| case.name == "unequal_area_triangles_missing_normals")
        .unwrap();
    assert!(missing.source_vertex_normals.is_none());
    assert!(missing.source_colours_rgb.is_none());
    assert_eq!(
        missing.source_faces_abcd,
        vec![[0, 1, 2, 2], [0, 3, 1, 1]]
    );
    let normals = legacy(K::MeshVertexNormals, &input(missing));
    assert_eq!(normals.len(), 5);
    assert_eq!(normals[4], Value::Point([0.; 3]));

    let empty = Value::Mesh(Arc::new(Mesh::default()));
    for kind in [
        K::MeshVertices,
        K::MeshFaces,
        K::MeshNormals,
        K::MeshVertexNormals,
    ] {
        assert!(legacy(kind, &empty).is_empty(), "{kind:?}");
    }
}

#[test]
fn legacy_types_are_not_grasshopper_face_or_vector_types() {
    assert_eq!(K::MeshVertices.spec().output, DataType::Point);
    assert_eq!(K::MeshFaces.spec().output, DataType::Number);
    assert_eq!(K::MeshNormals.spec().output, DataType::Point);
    assert_eq!(K::MeshVertexNormals.spec().output, DataType::Point);
}

#[test]
fn malformed_face_indices_and_cancelled_nonempty_mesh_are_errors() {
    let invalid = Value::Mesh(Arc::new(Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        triangles: vec![[0, 1, 99]],
    }));
    let valid = input(&cases()[0]);
    for kind in [K::MeshVertices, K::MeshFaces, K::MeshNormals] {
        assert!(mesh_fabrication::run_item(kind, &[&invalid], &|| false).is_err());
        assert!(mesh_fabrication::run_item(kind, &[&valid], &|| true).is_err());
    }
    assert!(gh_params_mesh::run_item(K::MeshVertexNormals, &[&invalid], &|| false).is_err());
    assert!(gh_params_mesh::run_item(K::MeshVertexNormals, &[&valid], &|| true).is_err());
}
