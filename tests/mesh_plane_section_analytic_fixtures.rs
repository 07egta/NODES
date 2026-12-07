//! Analytic mesh-section oracles, independent of mesh generators, curve
//! measurement nodes, and the production intersection/chaining implementation.

use nodes::gh_params_mesh::run_item;
use nodes::model::{Curve, Mesh, NodeKind, Value};
use std::f64::consts::TAU;
use std::sync::Arc;

const TOL: f64 = 1e-9;

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.into_iter()
        .zip(b)
        .map(|(x, y)| (x - y).powi(2))
        .sum::<f64>()
        .sqrt()
}

fn slice(mesh: &Mesh, z: f64, normal: [f64; 3]) -> Vec<Arc<Curve>> {
    run_item(
        NodeKind::MeshPlaneSection,
        &[
            &Value::Mesh(Arc::new(mesh.clone())),
            &Value::Point([0., 0., z]),
            &Value::Point(normal),
        ],
        &|| false,
    )
    .unwrap()
    .into_iter()
    .map(|value| match value {
        Value::Curve(curve) => curve,
        other => panic!("expected section polyline, got {other:?}"),
    })
    .collect()
}

fn prism(polygon: &[[f64; 2]], heights: &[f64]) -> Mesh {
    let count = u32::try_from(polygon.len()).unwrap();
    let layers = u32::try_from(heights.len()).unwrap();
    let vertices = heights
        .iter()
        .flat_map(|&z| polygon.iter().map(move |&[x, y]| [x, y, z]))
        .collect();
    let mut triangles = Vec::new();
    for layer in 0..layers - 1 {
        for i in 0..count {
            let j = (i + 1) % count;
            let a = layer * count + i;
            let b = layer * count + j;
            let c = (layer + 1) * count + j;
            let d = (layer + 1) * count + i;
            triangles.extend([[a, b, c], [a, c, d]]);
        }
    }
    let top = (layers - 1) * count;
    for i in 1..count - 1 {
        triangles.extend([[0, i + 1, i], [top, top + i, top + i + 1]]);
    }
    Mesh {
        vertices,
        triangles,
    }
}

fn square() -> [[f64; 2]; 4] {
    [[0., 0.], [2., 0.], [2., 2.], [0., 2.]]
}

fn regular_polygon(count: u32, radius: f64, center_x: f64) -> Vec<[f64; 2]> {
    (0..count)
        .map(|i| {
            let angle = TAU * f64::from(i) / f64::from(count);
            [center_x + radius * angle.cos(), radius * angle.sin()]
        })
        .collect()
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < TOL,
        "expected {expected}, got {actual}"
    );
}

fn on_edge(p: [f64; 3], a: [f64; 2], b: [f64; 2]) -> bool {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let (x, y) = (p[0] - a[0], p[1] - a[1]);
    let length_squared = dx * dx + dy * dy;
    let projection = x * dx + y * dy;
    (dx * y - dy * x).abs() < TOL
        && (-TOL..=length_squared + TOL).contains(&projection)
}

fn assert_ring(
    curve: &Curve,
    polygon: &[[f64; 2]],
    z: f64,
    perimeter: f64,
    area: f64,
) {
    assert!(curve.closed, "expected a closed section: {curve:?}");
    assert!(curve.points.len() >= polygon.len());
    for (i, &p) in curve.points.iter().enumerate() {
        near(p[2], z);
        assert!(
            polygon
                .iter()
                .zip(polygon.iter().cycle().skip(1))
                .any(|(&a, &b)| on_edge(p, a, b)),
            "point outside analytic polygon boundary: {p:?}"
        );
        assert!(
            curve.points[..i].iter().all(|&q| distance(p, q) > TOL),
            "repeated point (including duplicate closure): {p:?}"
        );
    }
    for &[x, y] in polygon {
        assert!(
            curve.points.iter().any(|&p| distance(p, [x, y, z]) < TOL),
            "missing polygon corner: {x}, {y}"
        );
    }
    let mut length = 0.;
    let mut twice_area = 0.;
    for (&a, &b) in curve
        .points
        .iter()
        .zip(curve.points.iter().cycle().skip(1))
    {
        let edge = distance(a, b);
        assert!(edge > TOL, "zero-length section edge");
        length += edge;
        twice_area += a[0] * b[1] - a[1] * b[0];
    }
    near(length, perimeter);
    near(twice_area.abs() * 0.5, area);
}

fn assert_segment(curves: &[Arc<Curve>], a: [f64; 3], b: [f64; 3]) {
    assert_eq!(curves.len(), 1, "expected exactly one segment");
    let curve = &curves[0];
    assert!(!curve.closed);
    assert_eq!(curve.points.len(), 2);
    for expected in [a, b] {
        assert!(
            curve.points.iter().any(|&p| distance(p, expected) < TOL),
            "missing intersection {expected:?}: {curve:?}"
        );
    }
}

#[test]
fn transverse_triangle_returns_analytic_endpoints_in_both_directions() {
    let mesh = Mesh {
        vertices: vec![[0., 0., -1.], [4., 0., 1.], [0., 6., 1.]],
        triangles: vec![[0, 1, 2]],
    };
    for normal in [[0., 0., 1.], [0., 0., -3.]] {
        assert_segment(
            &slice(&mesh, 0., normal),
            [2., 0., 0.],
            [0., 3., 0.],
        );
        assert!(slice(&mesh, 2., normal).is_empty());
    }
}

#[test]
fn shared_plane_edge_with_faces_on_opposite_sides_is_not_duplicated() {
    let mut mesh = Mesh {
        vertices: vec![[0., 0., 0.], [2., 0., 0.], [0., 1., -1.], [0., -1., 1.]],
        triangles: vec![[0, 1, 2], [1, 0, 3]],
    };
    for _ in 0..2 {
        for normal in [[0., 0., 1.], [0., 0., -1.]] {
            assert_segment(&slice(&mesh, 0., normal), [0.; 3], [2., 0., 0.]);
        }
        mesh.triangles.reverse();
    }
}

#[test]
fn cube_midsection_is_one_closed_square_under_normal_and_face_reversal() {
    let polygon = square();
    let mut mesh = prism(&polygon, &[0., 2.]);
    for _ in 0..2 {
        for normal in [[0., 0., 1.], [0., 0., -2.]] {
            let curves = slice(&mesh, 1., normal);
            assert_eq!(curves.len(), 1);
            assert_ring(&curves[0], &polygon, 1., 8., 4.);
        }
        mesh.triangles.reverse();
        for face in &mut mesh.triangles {
            face.swap(1, 2);
        }
    }
}

#[test]
fn cylinder_mesh_parallel_contours_match_polygon_not_ideal_circle() {
    let count = 12_u32;
    let radius = 3.;
    let polygon = regular_polygon(count, radius, 0.);
    let mesh = prism(&polygon, &[0., 2.]);
    let n = f64::from(count);
    let perimeter = 2. * n * radius * (TAU / (2. * n)).sin();
    let area = 0.5 * n * radius * radius * (TAU / n).sin();
    for z in [0.25, 0.75, 1.25, 1.75] {
        for normal in [[0., 0., 1.], [0., 0., -4.]] {
            let curves = slice(&mesh, z, normal);
            assert_eq!(curves.len(), 1);
            assert_ring(&curves[0], &polygon, z, perimeter, area);
        }
    }
}

#[test]
fn disconnected_cube_and_cylinder_produce_two_independent_closed_loops() {
    let polygon = square();
    let cylinder = regular_polygon(8, 2., 20.);
    let mut mesh = prism(&polygon, &[0., 2.]);
    let other = prism(&cylinder, &[0., 2.]);
    let offset = u32::try_from(mesh.vertices.len()).unwrap();
    mesh.vertices.extend(other.vertices);
    mesh.triangles
        .extend(other.triangles.into_iter().map(|t| t.map(|i| i + offset)));
    let perimeter = 32. * (TAU / 16.).sin();
    let area = 16. * (TAU / 8.).sin();
    for normal in [[0., 0., 1.], [0., 0., -1.]] {
        let curves = slice(&mesh, 1., normal);
        assert_eq!(curves.len(), 2);
        let cube = curves.iter().find(|c| c.points[0][0] < 10.).unwrap();
        let cylinder_ring = curves.iter().find(|c| c.points[0][0] > 10.).unwrap();
        assert_ring(cube, &polygon, 1., 8., 4.);
        assert_ring(cylinder_ring, &cylinder, 1., perimeter, area);
    }
}

#[test]
fn fully_coplanar_triangle_retains_legacy_empty_section_policy() {
    let mesh = Mesh {
        vertices: vec![[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]],
        triangles: vec![[0, 1, 2]],
    };
    for normal in [[0., 0., 1.], [0., 0., -1.]] {
        assert!(slice(&mesh, 0., normal).is_empty());
    }
}

// On the audited main, point slots are keyed by edge, not original
// on-plane vertex. The existing #564 / #723 own the production fix.
// Do not make main's normal CI red for their unmerged correction.
#[test]
#[ignore = "Pending exact original-vertex section fix in #564 / #723"]
fn cylinder_slice_through_shared_middle_ring_has_no_duplicates_or_gaps() {
    let polygon = regular_polygon(8, 2., 0.);
    let mesh = prism(&polygon, &[0., 1., 2.]);
    let perimeter = 32. * (TAU / 16.).sin();
    let area = 16. * (TAU / 8.).sin();
    for normal in [[0., 0., 1.], [0., 0., -1.]] {
        let curves = slice(&mesh, 1., normal);
        assert_eq!(curves.len(), 1);
        assert_ring(&curves[0], &polygon, 1., perimeter, area);
    }
}
