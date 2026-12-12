//! Independent, face-winding-only contract for the existing MeshUnify operation.
//! No normal generation, repair, remeshing, or outward-shell inference.
use nodes::mesh_fabrication::{audit, run_item, unify};
use nodes::model::{Mesh, NodeKind, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

fn tetra() -> Mesh {
    Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    }
}
fn square() -> Mesh {
    Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
    }
}
fn append(mut first: Mesh, second: Mesh) -> Mesh {
    let offset = first.vertices.len() as u32;
    first.vertices.extend(second.vertices);
    first.triangles.extend(
        second
            .triangles
            .into_iter()
            .map(|face| face.map(|v| v + offset)),
    );
    first
}
fn edge_directions(mesh: &Mesh) -> BTreeMap<(u32, u32), Vec<bool>> {
    let mut edges = BTreeMap::<_, Vec<bool>>::new();
    for &[a, b, c] in &mesh.triangles {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            edges.entry((u.min(v), u.max(v))).or_default().push(u < v);
        }
    }
    edges
}
fn assert_consistent(mesh: &Mesh) {
    for (edge, uses) in edge_directions(mesh) {
        assert!(uses.len() <= 2, "unexpected nonmanifold edge {edge:?}");
        if uses.len() == 2 {
            assert_ne!(uses[0], uses[1], "same winding across {edge:?}");
        }
    }
}
fn assert_same_geometry(input: &Mesh, output: &Mesh) {
    assert_eq!(
        input.vertices, output.vertices,
        "unify must not move vertices"
    );
    assert_eq!(input.triangles.len(), output.triangles.len());
    for (before, after) in input.triangles.iter().zip(&output.triangles) {
        let mut before = *before;
        let mut after = *after;
        before.sort_unstable();
        after.sort_unstable();
        assert_eq!(before, after, "face membership or ordering changed");
    }
}
fn flip(mesh: &mut Mesh, index: usize) {
    mesh.triangles[index].swap(1, 2);
}
fn no() -> bool {
    false
}

#[test]
fn closed_shell_repairs_only_the_reversed_face_and_is_idempotent() {
    let original = tetra();
    let mut input = original.clone();
    flip(&mut input, 2);
    assert_eq!(audit(&input, &no).unwrap().orientation_conflicts, 3);
    let result = unify(&input, &no).unwrap();
    assert_eq!(result, original);
    assert_same_geometry(&input, &result);
    assert_consistent(&result);
    assert!(audit(&result, &no).unwrap().closed_oriented());
    assert_eq!(unify(&result, &no).unwrap(), result);
    // A consistent inward shell stays inward; MeshUnify is not MeshFlip/repair.
    let mut inward = original.clone();
    for i in 0..inward.triangles.len() {
        flip(&mut inward, i);
    }
    assert_eq!(unify(&inward, &no).unwrap(), inward);
}

#[test]
fn open_surface_fixes_shared_edge_without_filling_the_boundary() {
    let mut input = square();
    flip(&mut input, 1);
    assert_eq!(audit(&input, &no).unwrap().boundary_edges, 4);
    assert_eq!(audit(&input, &no).unwrap().orientation_conflicts, 1);
    let result = unify(&input, &no).unwrap();
    assert_eq!(result, square());
    assert_same_geometry(&input, &result);
    assert_consistent(&result);
    let report = audit(&result, &no).unwrap();
    assert_eq!(report.boundary_edges, 4);
    assert_eq!(report.orientation_conflicts, 0);
    assert!(!report.closed_oriented());
}

#[test]
fn disconnected_shells_are_oriented_independently_without_forced_outwardness() {
    let first = tetra();
    let mut second = tetra();
    for vertex in &mut second.vertices {
        vertex[0] += 10.;
    }
    for i in 0..second.triangles.len() {
        flip(&mut second, i);
    }
    let expected = append(first, second);
    let mut input = expected.clone();
    flip(&mut input, 1);
    flip(&mut input, 6);
    let result = unify(&input, &no).unwrap();
    assert_eq!(result, expected);
    assert_same_geometry(&input, &result);
    assert_consistent(&result);
    assert!(audit(&result, &no).unwrap().closed_oriented());
    assert_eq!(unify(&result, &no).unwrap(), result);
}

#[test]
fn nonmanifold_edge_is_rejected_without_modifying_the_input() {
    let input = Mesh {
        vertices: vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [0., -1., 0.],
            [0., 0., 1.],
        ],
        triangles: vec![[0, 1, 2], [1, 0, 3], [0, 1, 4]],
    };
    let snapshot = input.clone();
    assert_eq!(audit(&input, &no).unwrap().non_manifold_edges, 1);
    assert!(unify(&input, &no).unwrap_err().contains("非多様体"));
    assert_eq!(input, snapshot);
}

#[test]
fn node_adapter_returns_the_same_mesh_as_the_existing_operation() {
    let mut input = square();
    flip(&mut input, 1);
    let values = [Value::Mesh(Arc::new(input.clone()))];
    let result = run_item(NodeKind::MeshUnify, &[&values[0]], &no).unwrap();
    assert_eq!(result.len(), 1);
    match &result[0] {
        Value::Mesh(mesh) => assert_eq!(mesh.as_ref(), &unify(&input, &no).unwrap()),
        _ => panic!("expected mesh output"),
    }
}

#[test]
fn cancelled_unify_does_not_return_partial_output() {
    assert!(unify(&tetra(), &|| true).is_err());
    assert!(unify(&square(), &|| true).is_err());
}
