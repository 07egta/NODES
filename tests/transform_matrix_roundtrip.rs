//! Analytic regression tests; not a comparison against the Rhino runtime.
use nodes::curve_geometry::CurveGeometry;
use nodes::gh_gaps::run_item;
use nodes::model::{Curve, Mesh, NodeKind, Value};
use std::sync::Arc;

fn p(v: [f64; 3]) -> Value {
    Value::Point(v)
}

fn run(kind: NodeKind, args: &[Value]) -> Result<Value, String> {
    let refs: Vec<_> = args.iter().collect();
    let mut out = run_item(kind, &refs, &|| false)?;
    assert_eq!(out.len(), 1);
    Ok(out.remove(0))
}

fn near(a: [f64; 3], b: [f64; 3]) {
    for (x, y) in a.into_iter().zip(b) {
        assert!((x - y).abs() < 1e-9, "{a:?} != {b:?}");
    }
}

fn point(v: Value) -> [f64; 3] {
    let Value::Point(v) = v else {
        panic!("point expected");
    };
    v
}

fn matrix(v: Value, inverse: bool) -> [Value; 6] {
    [
        v,
        p([-2., 1., 0.]),
        p([0., 3., 0.5]),
        p([0., 0., 4.]),
        p([10., -20., 30.]),
        Value::Number(if inverse { 1. } else { 0. }),
    ]
}

fn transform(v: Value, inverse: bool) -> Value {
    run(NodeKind::ApplyAffineMatrix, &matrix(v, inverse)).unwrap()
}

#[test]
fn matrix_row_order_translation_and_inverse() {
    let original = p([2., 3., 4.]);
    let mapped = transform(original.clone(), false);
    near(point(mapped.clone()), [9., -9., 46.]);
    near(point(transform(mapped, true)), point(original));
}

#[test]
fn reflected_mesh_preserves_outward_winding_and_round_trips() {
    let mesh = Arc::new(Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    });
    let mapped = transform(Value::Mesh(mesh.clone()), false);
    let Value::Mesh(after) = &mapped else {
        panic!("mesh expected");
    };
    assert_eq!(after.triangles[0], [0, 1, 2]);
    near(after.vertices[1], [8., -20., 30.]);
    near(after.vertices[2], [11., -17., 30.]);
    let Value::Mesh(roundtrip) = transform(mapped, true) else {
        panic!("mesh expected");
    };
    assert_eq!(roundtrip.triangles, mesh.triangles);
    for (&a, &b) in roundtrip.vertices.iter().zip(&mesh.vertices) {
        near(a, b);
    }
}

#[test]
fn exact_rational_circle_becomes_ellipse_and_round_trips() {
    let geometry = CurveGeometry::circle([1., 2., 3.], [0., 0., 1.], 2.).unwrap();
    let curve = Value::Curve(Arc::new(Curve {
        points: geometry.preview(32, &|| false).unwrap(),
        closed: true,
        geometry: Some(geometry.clone()),
    }));
    let mapped = transform(curve, false);
    let Value::Curve(after) = &mapped else {
        panic!("curve expected");
    };
    assert!(after.closed);
    let exact = after.geometry.as_ref().unwrap();
    for t in [0., 0.137, 0.25, 0.5, 0.91, 1.] {
        let original = geometry.point(t).unwrap();
        near(
            exact.point(t).unwrap(),
            point(transform(p(original), false)),
        );
    }
    let Value::Curve(roundtrip) = transform(mapped, true) else {
        panic!("curve expected");
    };
    for t in [0., 0.137, 0.5, 0.91, 1.] {
        near(
            roundtrip.geometry.as_ref().unwrap().point(t).unwrap(),
            geometry.point(t).unwrap(),
        );
    }
}

fn orient(v: Value, fit: bool, reverse: bool) -> Value {
    let a = [[1., 2., 3.], [3., 2., 3.], [2., 5., 3.]];
    let b = [[10., 20., 30.], [10., 24., 30.], [7., 23., 30.]];
    let (a, b) = if reverse { (b, a) } else { (a, b) };
    run(
        NodeKind::OrientThreePoints,
        &[
            v,
            p(a[0]),
            p(a[1]),
            p(a[2]),
            p(b[0]),
            p(b[1]),
            p(b[2]),
            Value::Number(if fit { 1. } else { 0. }),
        ],
    )
    .unwrap()
}

#[test]
fn three_point_rigid_and_triangle_fit_have_distinct_contracts() {
    near(
        point(orient(p([3., 2., 3.]), false, false)),
        [10., 22., 30.],
    );
    for (a, b) in [
        ([1., 2., 3.], [10., 20., 30.]),
        ([3., 2., 3.], [10., 24., 30.]),
        ([2., 5., 3.], [7., 23., 30.]),
        ([1., 2., 5.], [10., 20., 32.]),
    ] {
        let mapped = orient(p(a), true, false);
        near(point(mapped.clone()), b);
        near(point(orient(mapped, true, true)), a);
    }
    let original = [4., -2., 8.];
    let mapped = orient(p(original), false, false);
    near(point(orient(mapped, false, true)), original);
}

#[test]
fn direction_magnitude_does_not_change_orientation() {
    let args = [
        p([2., 2., 3.]),
        p([1., 2., 3.]),
        p([1e-20, 0., 0.]),
        p([0., 1e-20, 0.]),
        p([10., 20., 30.]),
        p([0., 1e8, 0.]),
        p([-1e8, 0., 0.]),
    ];
    near(
        point(run(NodeKind::OrientFrames, &args).unwrap()),
        [10., 21., 30.],
    );
}

#[test]
fn singular_nonfinite_degenerate_and_cancelled_inputs_fail() {
    let mut args = matrix(p([1., 2., 3.]), false);
    args[2] = args[1].clone();
    assert!(run(NodeKind::ApplyAffineMatrix, &args).is_err());
    args[2] = p([0., f64::NAN, 0.]);
    assert!(run(NodeKind::ApplyAffineMatrix, &args).is_err());
    let mut args = matrix(p([1., 2., 3.]), false);
    args[5] = Value::Number(2.);
    assert!(run(NodeKind::ApplyAffineMatrix, &args).is_err());
    let args = [
        p([1., 2., 3.]),
        p([0.; 3]),
        p([1., 0., 0.]),
        p([2., 0., 0.]),
        p([0.; 3]),
        p([1., 0., 0.]),
        p([0., 1., 0.]),
        Value::Number(1.),
    ];
    assert!(run(NodeKind::OrientThreePoints, &args).is_err());
    let args = matrix(p([1., 2., 3.]), false);
    let refs: Vec<_> = args.iter().collect();
    assert!(run_item(NodeKind::ApplyAffineMatrix, &refs, &|| true).is_err());
}

#[test]
fn nodes_are_registered_with_stable_serialized_names() {
    for (kind, expected) in [
        (NodeKind::OrientThreePoints, "orient_three_points"),
        (NodeKind::ApplyAffineMatrix, "apply_affine_matrix"),
    ] {
        assert!(NodeKind::all().contains(&kind));
        assert_eq!(kind.spec().category, "変形");
        let json = serde_json::to_string(&kind).unwrap();
        assert_eq!(json, format!("\"{expected}\""));
        assert_eq!(serde_json::from_str::<NodeKind>(&json).unwrap(), kind);
    }
}
