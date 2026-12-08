//! Hand-derived PLX expectations; no Rhino runtime capture is claimed.
use nodes::curve_nodes::{
    self,
    line_plane_event::{LinePlaneEvent, curve_line_plane_outputs, intersect_line_plane},
};
use nodes::model::{Curve, NodeKind, Value};

const O: [f64; 3] = [0.; 3];
const X: [f64; 3] = [1., 0., 0.];
const Y: [f64; 3] = [0., 1., 0.];
const TOL: f64 = 1e-10;

fn hit(a: [f64; 3], b: [f64; 3]) -> LinePlaneEvent {
    intersect_line_plane(a, b, O, X, Y, TOL)
        .unwrap()
        .unwrap()
}

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() <= TOL, "{actual} != {expected}");
}

#[test]
fn perpendicular_exterior_endpoint_and_reversed_parameters() {
    for (a, b, t) in [
        ([3., -7., -2.], [3., -7., 6.], 0.25),
        ([3., -7., 6.], [3., -7., -2.], 0.75),
        ([3., -7., 2.], [3., -7., 3.], -2.),
        ([3., -7., -3.], [3., -7., -2.], 3.),
        ([3., -7., 0.], [3., -7., 8.], 0.),
        ([3., -7., -8.], [3., -7., 0.], 1.),
    ] {
        let e = hit(a, b);
        assert_eq!(e.point, [3., -7., 0.]);
        assert_eq!(e.uv, [3., -7., 0.]);
        close(e.t, t);
        for ((start, end), point) in a.into_iter().zip(b).zip(e.point) {
            close(start + e.t * (end - start), point);
        }
    }
}

#[test]
fn translated_tilted_and_rolled_plane_coordinates() {
    // Origin (10,20,30), X=(0,1,0), Y=(0,0,1), normal=(1,0,0).
    // Intersection at (10,23,26), thus uv=(3,-4,0), not world XY.
    let a = [6., 19., 22.];
    let b = [14., 27., 30.];
    let origin = [10., 20., 30.];
    let z = [0., 0., 1.];
    let e = intersect_line_plane(a, b, origin, Y, z, TOL)
        .unwrap()
        .unwrap();
    assert_eq!(e.point, [10., 23., 26.]);
    assert_eq!(e.t, 0.5);
    assert_eq!(e.uv, [3., -4., 0.]);
    let rolled = intersect_line_plane(a, b, origin, z, [0., -1., 0.], TOL)
        .unwrap()
        .unwrap();
    assert_eq!(rolled.point, e.point);
    assert_eq!(rolled.t, e.t);
    assert_eq!(rolled.uv, [-4., -3., 0.]);

    // Non-axis-aligned 3-4-5 frame, with independently constructed endpoints.
    let oblique = intersect_line_plane(
        [12., 24.75, 26.],
        [16., 21.75, 26.],
        origin,
        [0.6, 0.8, 0.],
        z,
        TOL,
    )
    .unwrap()
    .unwrap();
    close(oblique.t, 0.25);
    for (actual, expected) in oblique.point.into_iter().zip([13., 24., 26.]) {
        close(actual, expected);
    }
    for (actual, expected) in oblique.uv.into_iter().zip([5., -4., 0.]) {
        close(actual, expected);
    }
}

#[test]
fn shallow_crossing_is_not_parallel() {
    let e = hit([0., 0., 1e-14], [2., 0., 2e-14]);
    close(e.t, -1.);
    assert_eq!(e.point, [-2., 0., 0.]);
    assert_eq!(e.uv, [-2., 0., 0.]);
}

#[test]
fn parallel_coplanar_zero_length_and_invalid_inputs() {
    assert_eq!(
        intersect_line_plane([0., 0., 2.], [5., 0., 2.], O, X, Y, TOL).unwrap(),
        None
    );
    assert!(intersect_line_plane(O, X, O, X, Y, TOL).is_err());
    assert!(intersect_line_plane(O, O, O, X, Y, TOL).is_err());
    assert!(intersect_line_plane(X, X, O, X, Y, TOL).is_err());
    assert!(intersect_line_plane(O, [0., 0., 1.], O, X, X, TOL).is_err());
    assert!(intersect_line_plane(O, [0., 0., 1.], O, X, Y, -1.).is_err());
    assert!(intersect_line_plane(O, [0., 0., 1.], O, X, Y, f64::NAN).is_err());
    assert!(intersect_line_plane(O, [0., 0., f64::INFINITY], O, X, Y, TOL).is_err());
}

#[test]
fn real_curve_adapter_separates_values_without_changing_legacy_node() {
    let a = Value::Point([3., -7., 2.]);
    let b = Value::Point([3., -7., 3.]);
    let line = curve_nodes::run_item(NodeKind::CurveLine, &[&a, &b], &|| false).unwrap();
    let Value::Curve(curve) = &line[0] else {
        panic!("expected CurveLine output");
    };
    let plane_origin = [1., 2., 0.];
    let values = curve_line_plane_outputs(curve, plane_origin, Y, [-1., 0., 0.], TOL)
        .unwrap()
        .unwrap();
    assert_eq!(
        values,
        [
            Value::Point([3., -7., 0.]),
            Value::Number(-2.),
            Value::Point([-9., -2., 0.]),
        ]
    );
    let origin = Value::Point(plane_origin);
    let normal = Value::Point([0., 0., 1.]);
    let tol = Value::Number(TOL);
    // Keep the persisted finite-segment node unchanged for existing projects.
    let legacy = curve_nodes::run_item(
        NodeKind::CurveLinePlane,
        &[&line[0], &origin, &normal, &tol],
        &|| false,
    )
    .unwrap();
    assert!(legacy.is_empty());

    let degenerate = Curve {
        points: vec![O, O],
        closed: false,
        geometry: None,
    };
    assert!(curve_line_plane_outputs(&degenerate, O, X, Y, TOL).is_err());
}
