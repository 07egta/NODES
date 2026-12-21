//! Independent analytic mesh port and path oracles for #1408.
use nodes::data_tree::validate_topology;
use nodes::mesh_output_ports::{
    EDGE_PORTS, FACE_NORMAL_PORTS, face_normals, mesh_edges, mesh_topology,
};
use nodes::model::{DataType, Mesh, Tree, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

fn mesh(vertices: Vec<[f64; 3]>, triangles: Vec<[u32; 3]>) -> Value {
    Value::Mesh(Arc::new(Mesh {
        vertices,
        triangles,
    }))
}

fn seam() -> Value {
    mesh(
        vec![
            [0., 0., 0.],
            [3., 0., 0.],
            [0., 3., 0.],
            [3., 0., 0.],
            [3., 3., 0.],
            [0., 3., 0.],
            [8., 8., 8.],
        ],
        vec![[0, 1, 2], [3, 4, 5]],
    )
}

fn tetrahedron() -> Value {
    mesh(
        vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    )
}

fn fan() -> Value {
    mesh(
        vec![
            [0., 0., 0.],
            [3., 0., 0.],
            [0., 3., 0.],
            [0., -3., 0.],
            [0., 0., 3.],
        ],
        vec![[0, 1, 2], [1, 0, 3], [0, 1, 4]],
    )
}

fn branch<'a>(tree: &'a Tree, path: &[u32]) -> &'a [Value] {
    tree.branches.get(path).unwrap()
}

fn numbers(values: &[f64]) -> Vec<Value> {
    values.iter().copied().map(Value::Number).collect()
}

fn lines(tree: &Tree, path: &[u32]) -> Vec<[[f64; 3]; 2]> {
    branch(tree, path)
        .iter()
        .map(|value| {
            let Value::Curve(curve) = value else {
                panic!("expected two-point line");
            };
            assert!(!curve.closed);
            assert_eq!(curve.points.len(), 2);
            [curve.points[0], curve.points[1]]
        })
        .collect()
}

#[test]
fn mesh_edges_port_order_geometry_and_empty_paths() {
    assert_eq!(EDGE_PORTS.map(|p| p.id), [1, 2, 3]);
    assert_eq!(EDGE_PORTS.map(|p| p.label), ["E1", "E2", "E3"]);
    assert_eq!(EDGE_PORTS.map(|p| p.kind), [DataType::Curve; 3]);
    let input = Tree {
        branches: BTreeMap::from([
            (vec![2, 5], vec![seam(), tetrahedron(), fan()]),
            (vec![2, 5, 0], vec![]),
            (vec![7], vec![Value::Mesh(Arc::new(Mesh::default()))]),
        ]),
    };
    let [e1, e2, e3] = mesh_edges(&input, &|| false).unwrap();
    let a = [0., 0., 0.];
    let b = [3., 0., 0.];
    let c = [0., 3., 0.];
    let d = [3., 3., 0.];
    assert_eq!(lines(&e1, &[2, 5, 0]), vec![[a, b], [a, c], [b, d], [c, d]]);
    assert_eq!(lines(&e2, &[2, 5, 0]), vec![[b, c]]);
    assert!(lines(&e3, &[2, 5, 0]).is_empty());
    assert!(lines(&e1, &[2, 5, 1]).is_empty());
    assert_eq!(lines(&e2, &[2, 5, 1]).len(), 6);
    assert!(lines(&e3, &[2, 5, 1]).is_empty());
    assert_eq!(lines(&e1, &[2, 5, 2]).len(), 6);
    assert!(lines(&e2, &[2, 5, 2]).is_empty());
    assert_eq!(lines(&e3, &[2, 5, 2]), vec![[a, b]]);
    for tree in [&e1, &e2, &e3] {
        assert_eq!(tree.branches.len(), 5);
        assert!(branch(tree, &[2, 5, 0, 0]).is_empty());
        assert!(branch(tree, &[7, 0]).is_empty());
        validate_topology(tree).unwrap();
    }
}

#[test]
fn topology_rows_preserve_raw_and_grouped_index_spaces() {
    let input = Tree {
        branches: BTreeMap::from([(vec![4, 9], vec![seam(), fan()])]),
    };
    let out = mesh_topology(&input, &|| false).unwrap();
    let expected = [
        [0., 0., 0.],
        [3., 0., 0.],
        [0., 3., 0.],
        [3., 3., 0.],
        [8., 8., 8.],
    ]
    .map(Value::Point);
    assert_eq!(branch(&out.vertices, &[4, 9, 0]), expected);
    assert_eq!(
        branch(&out.raw_to_topology, &[4, 9, 0]),
        numbers(&[0., 1., 2., 1., 3., 2., 4.])
    );
    assert_eq!(branch(&out.members, &[4, 9, 0, 1]), numbers(&[1., 3.]));
    assert_eq!(branch(&out.members, &[4, 9, 0, 2]), numbers(&[2., 5.]));
    assert_eq!(branch(&out.vertex_faces, &[4, 9, 0, 1]), numbers(&[0., 1.]));
    assert_eq!(
        branch(&out.vertex_neighbours, &[4, 9, 0, 1]),
        numbers(&[0., 2., 3.])
    );
    assert!(branch(&out.vertex_faces, &[4, 9, 0, 4]).is_empty());
    assert!(branch(&out.vertex_neighbours, &[4, 9, 0, 4]).is_empty());
    assert_eq!(
        branch(&out.raw_face_vertices, &[4, 9, 0, 1]),
        numbers(&[3., 4., 5.])
    );
    assert_eq!(
        branch(&out.topology_face_vertices, &[4, 9, 0, 1]),
        numbers(&[1., 3., 2.])
    );
    assert_eq!(
        branch(&out.edge_vertices, &[4, 9, 0, 2]),
        numbers(&[1., 2.])
    );
    assert_eq!(branch(&out.edge_faces, &[4, 9, 0, 2]), numbers(&[0., 1.]));
    assert_eq!(branch(&out.face_neighbours, &[4, 9, 0, 0]), numbers(&[1.]));
    assert_eq!(
        branch(&out.edge_faces, &[4, 9, 1, 0]),
        numbers(&[0., 1., 2.])
    );
    assert_eq!(
        branch(&out.face_neighbours, &[4, 9, 1, 1]),
        numbers(&[0., 2.])
    );
    for tree in [
        &out.vertices,
        &out.raw_to_topology,
        &out.members,
        &out.vertex_faces,
        &out.vertex_neighbours,
        &out.edge_vertices,
        &out.edge_faces,
        &out.raw_face_vertices,
        &out.topology_face_vertices,
        &out.face_neighbours,
    ] {
        validate_topology(tree).unwrap();
    }
}

#[test]
fn face_centre_and_normal_outputs_follow_original_triangle_order() {
    assert_eq!(FACE_NORMAL_PORTS.map(|p| p.id), [4, 5]);
    assert_eq!(FACE_NORMAL_PORTS.map(|p| p.label), ["C", "N"]);
    assert_eq!(FACE_NORMAL_PORTS.map(|p| p.kind), [DataType::Point; 2]);
    let input = Tree {
        branches: BTreeMap::from([(vec![3], vec![fan(), seam()]), (vec![8], vec![])]),
    };
    let [c, n] = face_normals(&input, &|| false).unwrap();
    assert_eq!(
        branch(&c, &[3, 0]),
        [
            Value::Point([1., 1., 0.]),
            Value::Point([1., -1., 0.]),
            Value::Point([1., 0., 1.]),
        ]
    );
    assert_eq!(
        branch(&n, &[3, 0]),
        [
            Value::Point([0., 0., 1.]),
            Value::Point([0., 0., 1.]),
            Value::Point([0., -1., 0.]),
        ]
    );
    assert_eq!(branch(&c, &[3, 1]).len(), 2);
    assert_eq!(branch(&n, &[3, 1]), vec![Value::Point([0., 0., 1.]); 2]);
    assert!(branch(&c, &[8, 0]).is_empty());
    assert!(branch(&n, &[8, 0]).is_empty());
}

#[test]
fn invalid_inputs_cancel_and_path_depth_fail_without_partial_outputs() {
    let bad_index = Tree::single(mesh(vec![[0., 0., 0.]], vec![[0, 1, 9]]));
    let wrong_type = Tree::single(Value::Number(1.));
    let collapsed = Tree::single(mesh(
        vec![[0., 0., 0.], [0., 0., 0.], [1., 0., 0.]],
        vec![[0, 1, 2]],
    ));
    for input in [&bad_index, &wrong_type, &collapsed] {
        assert!(mesh_edges(input, &|| false).is_err());
        assert!(mesh_topology(input, &|| false).is_err());
        assert!(face_normals(input, &|| false).is_err());
    }
    let valid = Tree::single(seam());
    assert!(mesh_edges(&valid, &|| true).is_err());
    assert!(mesh_topology(&valid, &|| true).is_err());
    assert!(face_normals(&valid, &|| true).is_err());
    let deep = Tree {
        branches: BTreeMap::from([(vec![0; 32], vec![seam()])]),
    };
    assert!(mesh_edges(&deep, &|| false).is_err());
    assert!(mesh_topology(&deep, &|| false).is_err());
    assert!(face_normals(&deep, &|| false).is_err());
}

#[test]
fn empty_entity_rows_do_not_collide_with_nested_input_paths() {
    let input = Tree {
        branches: BTreeMap::from([
            (vec![1], vec![Value::Mesh(Arc::new(Mesh::default()))]),
            (vec![1, 0], vec![seam()]),
            (vec![2], vec![]),
        ]),
    };
    let out = mesh_topology(&input, &|| false).unwrap();
    assert!(branch(&out.vertices, &[1, 0]).is_empty());
    assert!(branch(&out.members, &[1, 0, 0]).is_empty());
    assert_eq!(branch(&out.members, &[1, 0, 0, 0]), numbers(&[0.]));
    assert!(branch(&out.raw_face_vertices, &[2, 0, 0]).is_empty());
    assert!(branch(&out.edge_vertices, &[2, 0, 0]).is_empty());
}
