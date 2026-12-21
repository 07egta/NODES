use nodes::mesh_fabrication;
use nodes::model::{Mesh, NodeKind as K, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

fn run_node(kind: K, mesh: &Mesh) -> Result<Vec<Value>, String> {
    let input = Value::Mesh(Arc::new(mesh.clone()));
    mesh_fabrication::run_item(kind, &[&input], &|| false)
}

fn grid_with_holes(width: usize, height: usize, holes: &[(usize, usize)]) -> Mesh {
    let mut vertices = Vec::with_capacity((width + 1) * (height + 1));
    for y in 0..=height {
        for x in 0..=width {
            vertices.push([x as f64, y as f64, 0.]);
        }
    }
    let vertex = |x: usize, y: usize| (y * (width + 1) + x) as u32;
    let mut triangles = Vec::new();
    for y in 0..height {
        for x in 0..width {
            if holes.contains(&(x, y)) {
                continue;
            }
            let (a, b, c, d) = (
                vertex(x, y),
                vertex(x + 1, y),
                vertex(x, y + 1),
                vertex(x + 1, y + 1),
            );
            // Every retained face is wound +Z. Missing cells form real holes.
            triangles.extend([[a, b, d], [a, d, c]]);
        }
    }
    Mesh {
        vertices,
        triangles,
    }
}

fn tetra() -> Mesh {
    Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        triangles: vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]],
    }
}

// Deliberately simple reference: count every directed triangle half-edge by
// its undirected vertex-index pair, then keep only pairs used exactly once.
fn independent_naked_edges(mesh: &Mesh) -> Vec<(u32, u32)> {
    let mut uses: BTreeMap<(u32, u32), Vec<(u32, u32)>> = BTreeMap::new();
    for &[a, b, c] in &mesh.triangles {
        for (from, to) in [(a, b), (b, c), (c, a)] {
            uses.entry((from.min(to), from.max(to)))
                .or_default()
                .push((from, to));
        }
    }
    uses.into_values()
        .filter_map(|directed| (directed.len() == 1).then_some(directed[0]))
        .collect()
}

fn vertex_id(mesh: &Mesh, point: [f64; 3]) -> u32 {
    mesh.vertices
        .iter()
        .position(|candidate| *candidate == point)
        .expect("fixture coordinates are unique") as u32
}

fn naked_edges(mesh: &Mesh) -> Vec<(u32, u32)> {
    run_node(K::MeshBoundary, mesh)
        .unwrap()
        .into_iter()
        .map(|value| match value {
            Value::Curve(curve) => {
                assert!(!curve.closed);
                assert_eq!(curve.points.len(), 2);
                (
                    vertex_id(mesh, curve.points[0]),
                    vertex_id(mesh, curve.points[1]),
                )
            }
            other => panic!("expected a curve, got {other:?}"),
        })
        .collect()
}

fn boundary_loops(mesh: &Mesh) -> Vec<Vec<[f64; 3]>> {
    run_node(K::MeshBoundaryLoops, mesh)
        .unwrap()
        .into_iter()
        .map(|value| match value {
            Value::Curve(curve) => {
                assert!(curve.closed);
                assert!(curve.points.len() >= 3);
                assert_ne!(curve.points.first(), curve.points.last());
                curve.points.clone()
            }
            other => panic!("expected a curve, got {other:?}"),
        })
        .collect()
}

fn signed_xy_area(points: &[[f64; 3]]) -> f64 {
    let twice_area: f64 = (0..points.len())
        .map(|i| {
            let a = points[i];
            let b = points[(i + 1) % points.len()];
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    0.5 * twice_area
}

#[test]
fn naked_edges_match_independent_incidence_and_keep_face_direction() {
    let mesh = grid_with_holes(6, 6, &[(1, 1), (4, 4)]);
    let expected = independent_naked_edges(&mesh);
    let actual = naked_edges(&mesh);

    assert_eq!(actual, expected);
    // Outer perimeter (24) plus two independent four-edge hole rims.
    assert_eq!(actual.len(), 32);

    let mut reversed = mesh.clone();
    for triangle in &mut reversed.triangles {
        triangle.swap(1, 2);
    }
    let expected_reversed = independent_naked_edges(&reversed);
    let actual_reversed = naked_edges(&reversed);
    assert_eq!(actual_reversed, expected_reversed);
    assert_eq!(
        actual_reversed,
        actual.iter().map(|&(a, b)| (b, a)).collect::<Vec<_>>()
    );
}

#[test]
fn boundary_loops_include_outer_perimeter_and_every_hole_rim() {
    let mesh = grid_with_holes(6, 6, &[(1, 1), (4, 4)]);
    let loops = boundary_loops(&mesh);

    assert_eq!(loops.len(), 3);
    let mut lengths: Vec<_> = loops.iter().map(Vec::len).collect();
    lengths.sort_unstable();
    assert_eq!(lengths, vec![4, 4, 24]);

    let mut areas: Vec<_> = loops.iter().map(|ring| signed_xy_area(ring)).collect();
    areas.sort_by(f64::total_cmp);
    assert!((areas[0] + 1.).abs() < 1e-12);
    assert!((areas[1] + 1.).abs() < 1e-12);
    assert!((areas[2] - 36.).abs() < 1e-12);

    // Reversing every face reverses the outer and inner loop directions,
    // without changing the extracted geometry or the number of loops.
    let mut reversed = mesh.clone();
    for triangle in &mut reversed.triangles {
        triangle.swap(1, 2);
    }
    let mut reversed_areas: Vec<_> = boundary_loops(&reversed)
        .iter()
        .map(|ring| signed_xy_area(ring))
        .collect();
    reversed_areas.sort_by(f64::total_cmp);
    assert!((reversed_areas[0] + 36.).abs() < 1e-12);
    assert!((reversed_areas[1] - 1.).abs() < 1e-12);
    assert!((reversed_areas[2] - 1.).abs() < 1e-12);
}

#[test]
fn closed_mesh_has_no_naked_edges_or_boundary_loops() {
    let mesh = tetra();
    assert!(naked_edges(&mesh).is_empty());
    assert!(boundary_loops(&mesh).is_empty());
}

#[test]
fn non_manifold_edges_and_branching_boundary_are_not_guessed_into_loops() {
    let non_manifold_edge = Mesh {
        vertices: vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [0., -1., 0.],
            [0., 0., 1.],
        ],
        triangles: vec![[0, 1, 2], [1, 0, 3], [0, 1, 4]],
    };
    let edges = naked_edges(&non_manifold_edge);
    assert_eq!(edges.len(), 6);
    assert!(edges.iter().all(|&(a, b)| (a.min(b), a.max(b)) != (0, 1)));
    assert!(run_node(K::MeshBoundaryLoops, &non_manifold_edge).is_err());

    // Two otherwise valid open triangles share only one indexed vertex.
    let branching_boundary = Mesh {
        vertices: vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [-1., 0., 0.],
            [0., -1., 0.],
        ],
        triangles: vec![[0, 1, 2], [0, 3, 4]],
    };
    assert_eq!(naked_edges(&branching_boundary).len(), 6);
    assert!(run_node(K::MeshBoundaryLoops, &branching_boundary).is_err());
}

#[test]
fn inconsistent_winding_and_degenerate_faces_are_explicit_errors() {
    let mut inconsistent = grid_with_holes(6, 6, &[(1, 1), (4, 4)]);
    inconsistent.triangles[0].swap(1, 2);
    assert_eq!(
        naked_edges(&inconsistent),
        independent_naked_edges(&inconsistent)
    );
    assert!(run_node(K::MeshBoundaryLoops, &inconsistent).is_err());

    let degenerate = Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        triangles: vec![[0, 0, 1]],
    };
    assert!(run_node(K::MeshBoundary, &degenerate).is_err());
    assert!(run_node(K::MeshBoundaryLoops, &degenerate).is_err());
}
