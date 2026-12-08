//! Analytic contract for the existing scalar MeshArea node, not mass/centroid outputs.
use nodes::engine::Evaluator;
use nodes::mesh_fabrication::run_item;
use nodes::model::{Graph, Mesh, NodeKind, Value};
use std::sync::Arc;

fn no() -> bool {
    false
}

fn input(vertices: Vec<[f64; 3]>, triangles: Vec<[u32; 3]>) -> Mesh {
    Mesh {
        vertices,
        triangles,
    }
}

fn measure(mesh: Mesh) -> Result<f64, String> {
    let value = Value::Mesh(Arc::new(mesh));
    let values = run_item(NodeKind::MeshArea, &[&value], &no)?;
    let [Value::Number(area)] = values.as_slice() else {
        panic!("MeshArea must return one scalar number, got {values:?}");
    };
    Ok(*area)
}

fn report(name: &str, actual: f64, expected: f64) -> f64 {
    let absolute = (actual - expected).abs();
    let relative = if expected == 0. {
        None
    } else {
        Some(absolute / expected.abs())
    };
    eprintln!(
        "{name}: expected={expected:.17e}, actual={actual:.17e}, absolute={absolute:.17e}, relative={relative:?}"
    );
    assert!(actual.is_finite() && actual >= 0., "{name}: invalid area");
    absolute
}

fn check(name: &str, actual: f64, expected: f64) {
    let error = report(name, actual, expected);
    // No absolute tolerance floor: that would allow an incorrect zero for small faces.
    assert!(
        error <= expected.abs() * 2e-12,
        "{name}: area differs from analytic reference"
    );
}

fn oblique_triangle() -> Mesh {
    input(
        vec![[0., 0., 0.], [2., 0., 0.], [0., 1., 1.]],
        vec![[0, 1, 2]],
    )
}

#[test]
fn oblique_triangle_has_unsigned_scalar_area() {
    // Perpendicular legs of lengths 2 and sqrt(2), independent of the cross-product code.
    let mut mesh = oblique_triangle();
    check("triangle", measure(mesh.clone()).unwrap(), 2_f64.sqrt());
    mesh.triangles[0].swap(1, 2);
    check("reversed triangle", measure(mesh).unwrap(), 2_f64.sqrt());
}

#[test]
fn tilted_planar_rectangle_has_same_area_for_either_diagonal() {
    // Orthogonal edge vectors (2,1,2), (-4,4,2) of lengths 3 and 6.
    // Native Mesh is triangle-indexed; these are explicit fixtures, not quad meshing.
    let vertices = vec![[0., 0., 0.], [2., 1., 2.], [-2., 5., 4.], [-4., 4., 2.]];
    for (name, faces) in [
        ("diagonal AC", vec![[0, 1, 2], [0, 2, 3]]),
        ("diagonal BD", vec![[0, 1, 3], [1, 2, 3]]),
        ("mixed winding", vec![[2, 1, 0], [0, 2, 3]]),
    ] {
        check(
            name,
            measure(input(vertices.clone(), faces)).unwrap(),
            18.,
        );
    }
}

#[test]
fn cube_area_via_public_graph_evaluator_and_dimension_edit() {
    let mut graph = Graph::default();
    let cube = graph.add(NodeKind::Box, [0., 0.]).unwrap();
    let area = graph.add(NodeKind::MeshArea, [200., 0.]).unwrap();
    graph.connect(cube, area, "mesh").unwrap();
    let mut evaluator = Evaluator::default();
    for side in [7., 11.] {
        let node = graph.node_mut(cube).unwrap();
        for key in ["width", "depth", "height"] {
            node.params.insert(key.into(), side);
        }
        let result = evaluator.evaluate(&graph, &no);
        let mesh_tree = result.outputs[&cube].as_ref().unwrap();
        let [Value::Mesh(mesh)] = mesh_tree.branches[&vec![0]].as_slice() else {
            panic!("Box must produce one mesh");
        };
        assert_eq!(mesh.triangles.len(), 12);
        let area_tree = result.outputs[&area].as_ref().unwrap();
        let [Value::Number(actual)] = area_tree.branches[&vec![0]].as_slice() else {
            panic!("MeshArea graph output must be one number");
        };
        check("cube graph", *actual, 6. * side * side);
    }
}

#[test]
fn zero_area_faces_do_not_change_a_valid_face_sum() {
    let mut mesh = oblique_triangle();
    mesh.vertices.extend([[4., 0., 0.], [0., 0., 0.]]);
    let degenerate = [[0, 0, 1], [0, 1, 3], [0, 4, 2]];
    // Repeated index, three distinct collinear points, coincident distinct indices.
    let only = input(mesh.vertices.clone(), degenerate.to_vec());
    check("only degenerate faces", measure(only).unwrap(), 0.);
    mesh.triangles.extend(degenerate);
    check("mixed valid and degenerate", measure(mesh).unwrap(), 2_f64.sqrt());
    check("empty mesh", measure(Mesh::default()).unwrap(), 0.);
}

#[test]
fn duplicate_positive_faces_are_counted_not_repaired() {
    let mut mesh = oblique_triangle();
    mesh.triangles.push([2, 1, 0]);
    check("duplicated face", measure(mesh).unwrap(), 2. * 2_f64.sqrt());
}

#[test]
fn malformed_input_fails_the_whole_scalar_node() {
    let mut broken = oblique_triangle();
    // Keep a valid face first: the result must be an error, not its partial area.
    broken.triangles.push([0, 1, 99]);
    assert!(measure(broken).unwrap_err().contains("範囲外"));

    for coordinate in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e9 + 1.] {
        let mut referenced = oblique_triangle();
        referenced.vertices[1][0] = coordinate;
        assert!(measure(referenced).unwrap_err().contains("無効"));
        let mut unreferenced = oblique_triangle();
        unreferenced.vertices.push([coordinate, 0., 0.]);
        assert!(measure(unreferenced).unwrap_err().contains("無効"));
    }
    let number = Value::Number(1.);
    assert!(run_item(NodeKind::MeshArea, &[&number], &no).is_err());
    assert!(run_item(NodeKind::MeshArea, &[], &no).is_err());
    let value = Value::Mesh(Arc::new(oblique_triangle()));
    assert!(run_item(NodeKind::MeshArea, &[&value], &|| true).is_err());
}

fn scaled_triangle(scale: f64, offset: f64) -> Mesh {
    // Both perpendicular legs have length 3*scale.
    let vertices = [[0., 0., 0.], [2., 1., 2.], [-2., 2., 1.]]
        .map(|point| point.map(|x| x * scale + offset));
    input(vertices.to_vec(), vec![[0, 1, 2]])
}

#[test]
fn positive_area_obeys_square_scaling_and_representable_translation() {
    for scale in [1e-6, 1., 1e6, 2_f64.powi(26)] {
        check(
            "scaled triangle",
            measure(scaled_triangle(scale, 0.)).unwrap(),
            4.5 * scale * scale,
        );
    }
    // A dyadic step is exactly representable at this translation; avoid
    // confusing input-coordinate quantization with the measurement error.
    let scale = 2_f64.powi(-20);
    check(
        "translated small triangle",
        measure(scaled_triangle(scale, 2_f64.powi(29))).unwrap(),
        4.5 * scale * scale,
    );
}

#[test]
fn extreme_small_positive_area_is_a_characterization_not_a_precision_gate() {
    let scale = 1e-90;
    let expected = 4.5 * scale * scale;
    assert!(expected > 0.);
    // The current sqrt(dot(cross,cross)) can underflow here. Report the error
    // without requiring a known-wrong zero or claiming accuracy at this scale.
    report(
        "extreme small triangle (informational)",
        measure(scaled_triangle(scale, 0.)).unwrap(),
        expected,
    );
}
