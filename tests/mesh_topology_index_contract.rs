//! Fixed analytic contracts for original indices vs exact-position topology.
use nodes::mesh_fabrication;
use nodes::mesh_topology_queries;
use nodes::mesh_topology_view::{EdgeClass, MeshTopologyView, TopologyVertexId as T};
use nodes::model::{Mesh, NodeKind as K, Value};
use std::sync::Arc;

fn go() -> bool {
    false
}

fn seam() -> Mesh {
    Mesh {
        vertices: vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [1., 0., 0.],
            [1., 1., 0.],
            [0., 1., 0.],
            [2., 2., 0.],
            [1. + f64::EPSILON, 0., 0.],
            [-0., 0., 0.],
        ],
        triangles: vec![[0, 1, 2], [3, 4, 5]],
    }
}

fn numbers(ids: &[usize]) -> Vec<Value> {
    ids.iter().map(|&i| Value::Number(i as f64)).collect()
}

fn raw_query(kind: K, mesh: &Value, a: f64, b: f64) -> Vec<Value> {
    mesh_topology_queries::run(kind, &[mesh, &Value::Number(a), &Value::Number(b)], &go).unwrap()
}

fn raw_edges(kind: K, mesh: &Value) -> Vec<[[f64; 3]; 2]> {
    mesh_fabrication::run_item(kind, &[mesh], &go)
        .unwrap()
        .into_iter()
        .map(|value| {
            let Value::Curve(curve) = value else {
                panic!("expected a line curve");
            };
            assert!(!curve.closed);
            assert_eq!(curve.points.len(), 2);
            [curve.points[0], curve.points[1]]
        })
        .collect()
}

#[test]
fn split_seam_distinguishes_both_index_spaces_without_editing_mesh() {
    let mesh = seam();
    let before = mesh.clone();
    let view = MeshTopologyView::build(&mesh, &go).unwrap();
    assert_eq!(
        (0..9).map(|i| view.topology_id(i)).collect::<Vec<_>>(),
        [0, 1, 2, 1, 3, 2, 4, 5, 0].map(|i| Some(T(i)))
    );
    assert_eq!(view.points().len(), 6);
    assert_eq!(view.mesh_vertex_indices(T(0)), Some(&[0, 8][..]));
    assert_eq!(view.mesh_vertex_indices(T(1)), Some(&[1, 3][..]));
    assert_eq!(view.mesh_vertex_indices(T(2)), Some(&[2, 5][..]));
    assert_eq!(view.mesh_vertex_indices(T(5)), Some(&[7][..]));
    assert_eq!(view.vertex_faces(T(1)), Some(&[0, 1][..]));
    assert_eq!(view.vertex_faces(T(4)), Some(&[][..]));
    assert_eq!(view.topology_id(9), None);
    assert_eq!(view.mesh_vertex_indices(T(6)), None);
    assert_eq!(view.face_vertices(0), Some([T(0), T(1), T(2)]));
    assert_eq!(view.face_vertices(1), Some([T(1), T(3), T(2)]));
    assert_eq!(view.face_vertices(2), None);
    assert_eq!(mesh, before);

    let input = Value::Mesh(Arc::new(mesh));
    let face_indices = mesh_fabrication::run_item(K::MeshFaces, &[&input], &go).unwrap();
    assert_eq!(face_indices, numbers(&[0, 1, 2, 3, 4, 5]));
    assert_eq!(
        mesh_fabrication::run_item(K::MeshVertices, &[&input], &go)
            .unwrap()
            .len(),
        9
    );
    assert_eq!(
        raw_query(K::MeshVertexFacets, &input, 1., 0.),
        numbers(&[0])
    );
    assert_eq!(
        raw_query(K::MeshVertexFacets, &input, 3., 0.),
        numbers(&[1])
    );
    assert!(raw_query(K::MeshFacetNeighbours, &input, 0., 0.).is_empty());
    assert_eq!(view.face_neighbours(0, &go).unwrap(), vec![1]);
}

#[test]
fn split_seam_has_six_raw_edges_but_five_topology_edges() {
    let mesh = seam();
    let view = MeshTopologyView::build(&mesh, &go).unwrap();
    let input = Value::Mesh(Arc::new(mesh.clone()));
    let expected =
        [[0, 1], [0, 2], [1, 2], [3, 4], [3, 5], [4, 5]].map(|pair| pair.map(|i| mesh.vertices[i]));
    assert_eq!(raw_edges(K::MeshEdges, &input), expected);
    // Naked edges keep the winding of their single face (0-1-2 and 3-4-5).
    let naked =
        [[0, 1], [2, 0], [1, 2], [3, 4], [5, 3], [4, 5]].map(|pair| pair.map(|i| mesh.vertices[i]));
    assert_eq!(raw_edges(K::MeshBoundary, &input), naked);
    assert_eq!(
        view.edges().map(|(edge, _)| edge).collect::<Vec<_>>(),
        vec![
            (T(0), T(1)),
            (T(0), T(2)),
            (T(1), T(2)),
            (T(1), T(3)),
            (T(2), T(3))
        ]
    );
    assert_eq!(view.edge_faces(T(2), T(1)), Some(&[0, 1][..]));
    assert_eq!(view.edge_class(T(1), T(2)), Some(EdgeClass::Interior));
    assert_eq!(
        view.edges()
            .filter(|(e, _)| view.edge_class(e.0, e.1) == Some(EdgeClass::Boundary))
            .count(),
        4
    );
    assert_eq!(view.edge_faces(T(0), T(3)), None);
    assert_eq!(view.edge_faces(T(0), T(0)), None);
}

#[test]
fn nonmanifold_edge_returns_sorted_faces_and_excludes_point_only_contact() {
    let mesh = Mesh {
        vertices: vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [0., -1., 0.],
            [0., 0., 1.],
            [-1., 0., 0.],
            [-1., -1., 0.],
        ],
        triangles: vec![[0, 5, 6], [1, 0, 3], [0, 1, 4], [0, 1, 2]],
    };
    let view = MeshTopologyView::build(&mesh, &go).unwrap();
    let input = Value::Mesh(Arc::new(mesh));
    assert_eq!(view.edge_class(T(1), T(0)), Some(EdgeClass::NonManifold));
    assert_eq!(view.edge_faces(T(1), T(0)), Some(&[1, 2, 3][..]));
    assert_eq!(view.vertex_faces(T(0)), Some(&[0, 1, 2, 3][..]));
    assert_eq!(view.face_neighbours(2, &go).unwrap(), vec![1, 3]);
    assert!(view.face_neighbours(0, &go).unwrap().is_empty());
    assert_eq!(
        raw_query(K::MeshEdgeFacets, &input, 1., 0.),
        numbers(&[1, 2, 3])
    );
    assert_eq!(
        raw_query(K::MeshFacetNeighbours, &input, 2., 0.),
        numbers(&[1, 3])
    );
    assert_eq!(raw_edges(K::MeshBoundary, &input).len(), 9);
    assert_eq!(raw_edges(K::MeshNonManifold, &input).len(), 1);
}

#[test]
fn tetrahedron_has_no_boundary_and_all_other_faces_are_neighbours() {
    let mesh = Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        triangles: vec![[2, 0, 3], [0, 2, 1], [1, 2, 3], [0, 1, 3]],
    };
    let view = MeshTopologyView::build(&mesh, &go).unwrap();
    let input = Value::Mesh(Arc::new(mesh));
    assert_eq!(view.edges().count(), 6);
    assert!(
        view.edges()
            .all(|(e, _)| view.edge_class(e.0, e.1) == Some(EdgeClass::Interior))
    );
    assert!(raw_edges(K::MeshBoundary, &input).is_empty());
    assert_eq!(view.face_neighbours(1, &go).unwrap(), vec![0, 2, 3]);
    assert_eq!(
        raw_query(K::MeshFacetNeighbours, &input, 1., 0.),
        numbers(&[0, 2, 3])
    );
}

#[test]
fn invalid_inputs_and_cancellation_do_not_create_repaired_meshes() {
    let empty = MeshTopologyView::build(&Mesh::default(), &go).unwrap();
    assert!(empty.points().is_empty());
    assert_eq!(empty.edges().count(), 0);
    assert!(empty.face_neighbours(0, &go).is_err());
    assert!(MeshTopologyView::build(&Mesh::default(), &|| true).is_err());
    let mut invalid = seam();
    invalid.triangles[0] = [0, 1, 3];
    assert!(MeshTopologyView::build(&invalid, &go).is_err());
    invalid.triangles[0] = [0, 1, 99];
    assert!(MeshTopologyView::build(&invalid, &go).is_err());
    invalid = seam();
    invalid.vertices[0][0] = f64::NAN;
    assert!(MeshTopologyView::build(&invalid, &go).is_err());
    let valid = MeshTopologyView::build(&seam(), &go).unwrap();
    assert!(valid.face_neighbours(0, &|| true).is_err());
}
