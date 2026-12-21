//! Independent analytic oracles for legacy OrientFrames and OrientDirectionAtPoints.
//! PlaneToPlane is active placement, not a passive coordinate-basis change:
//! https://developer.rhino3d.com/api/rhinocommon/rhino.geometry.transform/planetoplane
//! GH Orient also exposes a Transform output, which the legacy Value API lacks:
//! https://grasshopperdocs.com/components/grasshoppertransform/orient.html
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::gh_gaps::run_item;
use nodes::model::{Curve, Mesh, NodeKind, Value};
use std::sync::Arc;

type Frame = [[f64; 3]; 3];

// X = (3/5, 4/5, 0), Y = (-4/5, 3/5, 0), Z = (0, 0, 1).
// The Y hint is deliberately oblique and the input axes are not unit length.
const SOURCE: Frame = [[10., -20., 30.], [3., 4., 0.], [-1., 7., 0.]];
// X = (0, 0, 1), Y = (1, 0, 0), Z = (0, 1, 0).
const TARGET: Frame = [[-7., 11., 5.], [0., 0., 2.], [5., 0., 3.]];

fn run(kind: NodeKind, args: &[Value]) -> Result<Value, String> {
    let refs: Vec<_> = args.iter().collect();
    let mut values = run_item(kind, &refs, &|| false)?;
    assert_eq!(values.len(), 1);
    Ok(values.remove(0))
}

fn orient(geometry: Value, from: Frame, to: Frame) -> Result<Value, String> {
    let args = [
        geometry,
        Value::Point(from[0]),
        Value::Point(from[1]),
        Value::Point(from[2]),
        Value::Point(to[0]),
        Value::Point(to[1]),
        Value::Point(to[2]),
    ];
    run(NodeKind::OrientFrames, &args)
}

fn point(value: Value) -> [f64; 3] {
    let Value::Point(p) = value else {
        panic!("expected a point");
    };
    p
}

fn near(actual: [f64; 3], expected: [f64; 3]) {
    for (a, e) in actual.into_iter().zip(expected) {
        assert!((a - e).abs() <= 1e-9, "{actual:?} != {expected:?}");
    }
}

fn delta(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

#[test]
fn compound_rotated_frames_map_world_points_and_reverse() {
    // Expected coordinates are expanded by hand from the 3-4-5 frame.
    // The normal sample must remain off-plane, not project onto the target.
    for (input, expected) in [
        ([10., -20., 30.], [-7., 11., 5.]),
        ([13., -16., 30.], [-7., 11., 10.]),
        ([6., -17., 30.], [-2., 11., 5.]),
        ([10., -20., 35.], [-7., 16., 5.]),
        ([12., -9., 34.], [-2., 15., 15.]),
    ] {
        let mapped = orient(Value::Point(input), SOURCE, TARGET).unwrap();
        near(point(mapped.clone()), expected);
        near(point(orient(mapped, TARGET, SOURCE).unwrap()), input);
        near(
            point(orient(Value::Point(input), SOURCE, SOURCE).unwrap()),
            input,
        );
    }
}

#[test]
fn translation_changes_points_but_not_displacements() {
    let mut translated = SOURCE;
    translated[0] = [30., -24., 37.];
    let a = [10., -20., 30.];
    let b = [12., -9., 34.];
    let pa = point(orient(Value::Point(a), SOURCE, translated).unwrap());
    let pb = point(orient(Value::Point(b), SOURCE, translated).unwrap());
    near(pa, [30., -24., 37.]);
    near(pb, [32., -13., 41.]);
    near(delta(pb, pa), [2., 11., 4.]);

    // Legacy Value::Point is positional, even when used to encode axis inputs.
    // Represent a free vector as a difference of transformed endpoints.
    let pa = point(orient(Value::Point(a), SOURCE, TARGET).unwrap());
    let pb = point(orient(Value::Point(b), SOURCE, TARGET).unwrap());
    near(delta(pb, pa), [5., 4., 10.]);
    near(
        point(orient(Value::Point([0.; 3]), SOURCE, translated).unwrap()),
        [20., -4., 7.],
    );
}

#[test]
fn right_handed_mesh_keeps_vertex_order_and_normal_orientation() {
    let mesh = Arc::new(Mesh {
        vertices: vec![[10., -20., 30.], [13., -16., 30.], [6., -17., 30.]],
        triangles: vec![[0, 1, 2]],
    });
    let mapped = orient(Value::Mesh(mesh.clone()), SOURCE, TARGET).unwrap();
    let Value::Mesh(output) = &mapped else {
        panic!("expected a mesh");
    };
    assert_eq!(output.triangles, mesh.triangles);
    assert_eq!(output.vertices.len(), 3);
    let expected_vertices = [[-7., 11., 5.], [-7., 11., 10.], [-2., 11., 5.]];
    for (&actual, expected) in output.vertices.iter().zip(expected_vertices) {
        near(actual, expected);
    }
    let u = delta(output.vertices[1], output.vertices[0]);
    let v = delta(output.vertices[2], output.vertices[0]);
    // The known cross product is +25 along world Y, not -Y.
    near(
        [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ],
        [0., 25., 0.],
    );
    let Value::Mesh(restored) = orient(mapped, TARGET, SOURCE).unwrap() else {
        panic!("expected a mesh");
    };
    assert_eq!(restored.triangles, mesh.triangles);
    for (&actual, &expected) in restored.vertices.iter().zip(&mesh.vertices) {
        near(actual, expected);
    }
}

#[test]
fn rational_curve_retains_exact_geometry_and_native_domain() {
    let points = vec![[10., -20., 30.], [12., -9., 34.]];
    let nurbs = NurbsCurve::new(1, points.clone(), vec![1., 3.], vec![2., 2., 6., 6.]).unwrap();
    let curve = Value::Curve(Arc::new(Curve {
        points,
        closed: false,
        geometry: Some(CurveGeometry::nurbs(nurbs)),
    }));
    let mapped = orient(curve, SOURCE, TARGET).unwrap();
    let Value::Curve(output) = &mapped else {
        panic!("expected a curve");
    };
    assert!(!output.closed);
    let geometry = output.geometry.as_ref().unwrap();
    assert!(geometry.as_nurbs().is_some());
    assert_eq!(geometry.domain(), [2., 6.]);
    // CurveGeometry::point takes normalized t, despite the native domain [2, 6].
    // At t=0.5, native u=4 and weights 1:3 give 1/4 A + 3/4 B.
    near(geometry.point(0.).unwrap(), [-7., 11., 5.]);
    near(geometry.point(0.5).unwrap(), [-3.25, 14., 12.5]);
    near(geometry.point(1.).unwrap(), [-2., 15., 15.]);
    let Value::Curve(restored) = orient(mapped, TARGET, SOURCE).unwrap() else {
        panic!("expected a curve");
    };
    let geometry = restored.geometry.as_ref().unwrap();
    assert_eq!(geometry.domain(), [2., 6.]);
    near(geometry.point(0.5).unwrap(), [11.5, -11.75, 33.]);
}

#[test]
fn invalid_frame_axes_are_errors_not_silent_identity() {
    for frame in [
        [[0.; 3], [0.; 3], [0., 1., 0.]],
        [[0.; 3], [1., 0., 0.], [-2., 0., 0.]],
        [[0.; 3], [1., 0., 0.], [1., 1e-14, 0.]],
        [[0.; 3], [1., 0., 0.], [f64::NAN, 1., 0.]],
    ] {
        assert!(orient(Value::Point([1., 2., 3.]), frame, TARGET).is_err());
        assert!(orient(Value::Point([1., 2., 3.]), SOURCE, frame).is_err());
    }
}

#[test]
fn point_and_direction_uses_anchors_and_not_direction_lengths() {
    let args = [
        Value::Point([3., 5., 7.]),
        Value::Point([1., 2., 3.]),
        Value::Point([0., 2., 0.]),
        Value::Point([10., 20., 30.]),
        Value::Point([0., 0., 7.]),
    ];
    let mapped = run(NodeKind::OrientDirectionAtPoints, &args).unwrap();
    // +90 degrees about world X: (2, 3, 4) -> (2, -4, 3).
    near(point(mapped.clone()), [12., 16., 33.]);
    let reverse = [
        mapped,
        args[3].clone(),
        args[4].clone(),
        args[1].clone(),
        args[2].clone(),
    ];
    near(
        point(run(NodeKind::OrientDirectionAtPoints, &reverse).unwrap()),
        [3., 5., 7.],
    );
}
