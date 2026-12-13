//! Independent world-axis frame fixtures for DisplayBoundingBox.
//! The GH oriented Box contract is broader; see the accompanying audit.
use nodes::curve_geometry::CurveGeometry;
use nodes::gh_gaps2::run_item;
use nodes::model::{Curve, Mesh, NodeKind, Value};
use std::sync::Arc;

type Point = [f64; 3];

fn polyline(points: Vec<Point>, closed: bool) -> Value {
    Value::Curve(Arc::new(Curve {
        points,
        closed,
        geometry: None,
    }))
}

fn frame(value: &Value) -> Vec<Value> {
    match run_item(NodeKind::DisplayBoundingBox, &[value], &|| false) {
        Ok(output) => output,
        Err(error) => panic!("bounding frame failed: {error}"),
    }
}

fn assert_frame(value: &Value, source: &[Point], lo: Point, hi: Point) {
    let output = frame(value);
    let [x0, y0, z0] = lo;
    let [x1, y1, z1] = hi;
    let expected = [
        vec![[x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0]],
        vec![[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
        vec![[x0, y0, z0], [x0, y0, z1]],
        vec![[x1, y0, z0], [x1, y0, z1]],
        vec![[x1, y1, z0], [x1, y1, z1]],
        vec![[x0, y1, z0], [x0, y1, z1]],
    ];
    assert_eq!(output.len(), expected.len());
    for (index, (value, points)) in output.iter().zip(expected).enumerate() {
        let Value::Curve(curve) = value else {
            panic!("expected a plain frame curve");
        };
        assert_eq!(curve.points, points);
        assert_eq!(curve.closed, index < 2);
        assert!(curve.geometry.is_none());
    }
    for axis in 0..3 {
        assert!(
            source
                .iter()
                .all(|p| p[axis] >= lo[axis] && p[axis] <= hi[axis])
        );
        // Each tight face must have at least one source vertex on it.
        assert!(source.iter().any(|p| p[axis] == lo[axis]));
        assert!(source.iter().any(|p| p[axis] == hi[axis]));
    }
}

#[test]
fn rotated_mesh_has_tight_negative_world_bounds() {
    // Half-axes (3,4,0), (-8,6,0), (0,0,2) are orthogonal.
    // Their absolute component sums are (11,10,2).
    let center = [-30., -40., -7.];
    let mut points = Vec::new();
    for z in [-2., 2.] {
        for (u, v) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
            points.push([
                center[0] + 3. * u - 8. * v,
                center[1] + 4. * u + 6. * v,
                center[2] + z,
            ]);
        }
    }
    let mesh = Value::Mesh(Arc::new(Mesh {
        vertices: points.clone(),
        triangles: vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ],
    }));
    assert_frame(&mesh, &points, [-41., -50., -9.], [-19., -30., -5.]);
}

#[test]
fn horizontal_and_tilted_planar_curves() {
    let flat = vec![[-7., -9., -3.], [-2., -8., -3.], [-5., -4., -3.]];
    assert_frame(
        &polyline(flat.clone(), true),
        &flat,
        [-7., -9., -3.],
        [-2., -4., -3.],
    );
    // z = x + y: planar does not imply a zero world-axis extent.
    let tilted = vec![[-7., -9., -16.], [-2., -8., -10.], [-5., -4., -9.]];
    assert_frame(
        &polyline(tilted.clone(), true),
        &tilted,
        [-7., -9., -16.],
        [-2., -4., -9.],
    );
}

#[test]
fn point_line_and_coincident_vertices_keep_zero_extents() {
    let p = [-8., 2., -0.25];
    assert_frame(&Value::Point(p), &[p], p, p);
    let repeated = vec![p; 3];
    assert_frame(&polyline(repeated.clone(), false), &repeated, p, p);
    let line = vec![[2., -5., -7.], [2., -5., -3.], [2., -5., -9.]];
    assert_frame(
        &polyline(line.clone(), false),
        &line,
        [2., -5., -9.],
        [2., -5., -3.],
    );
}

#[test]
fn thin_translated_curve_does_not_expand_or_collapse() {
    // Exactly representable increments at a large, negative coordinate.
    let x = -536_870_912.;
    let d = 1. / 1024.;
    let points = vec![[x, 0., -1.], [x + d, d, -1.]];
    assert_frame(
        &polyline(points.clone(), false),
        &points,
        [x, 0., -1.],
        [x + d, d, -1.],
    );
}

#[test]
fn empty_invalid_and_unsupported_inputs_are_errors() {
    let inputs = [
        polyline(Vec::new(), false),
        Value::Mesh(Arc::new(Mesh::default())),
        Value::Number(1.),
        Value::Point([f64::INFINITY, 0., 0.]),
        polyline(vec![[0.; 3], [f64::NAN, 1., 2.]], false),
        polyline(vec![[0.; 3], [1e9 + 1., 0., 0.]], false),
        Value::Mesh(Arc::new(Mesh {
            vertices: vec![[0.; 3], [1., f64::NAN, 2.]],
            triangles: Vec::new(),
        })),
    ];
    for input in &inputs {
        assert!(run_item(NodeKind::DisplayBoundingBox, &[input], &|| false).is_err());
    }
    assert!(run_item(NodeKind::DisplayBoundingBox, &[], &|| false).is_err());
    assert!(
        run_item(
            NodeKind::DisplayBoundingBox,
            &[&Value::Point([0.; 3])],
            &|| true
        )
        .is_err()
    );
}

#[test]
#[ignore = "Known gap: exact curve extrema are not computed from preview samples"]
fn exact_circle_must_eventually_enclose_unsampled_extrema() {
    let geometry = match CurveGeometry::circle([0.; 3], [0., 0., 1.], 2.) {
        Ok(value) => value,
        Err(error) => panic!("circle construction failed: {error}"),
    };
    // Three valid points on the exact circle, deliberately omitting axis extrema.
    let mut points = Vec::new();
    for t in [0., 1. / 3., 2. / 3.] {
        match geometry.point(t) {
            Ok(point) => points.push(point),
            Err(error) => panic!("circle evaluation failed: {error}"),
        }
    }
    let value = Value::Curve(Arc::new(Curve {
        points,
        closed: true,
        geometry: Some(geometry),
    }));
    let output = frame(&value);
    let Value::Curve(lower_ring) = &output[0] else {
        panic!("expected lower frame ring");
    };
    // Analytic radius extrema, not the extrema of the three sample vertices.
    assert!((lower_ring.points[0][0] + 2.).abs() <= 1e-12);
    assert!((lower_ring.points[0][1] + 2.).abs() <= 1e-12);
    assert!((lower_ring.points[2][0] - 2.).abs() <= 1e-12);
    assert!((lower_ring.points[2][1] - 2.).abs() <= 1e-12);
}
