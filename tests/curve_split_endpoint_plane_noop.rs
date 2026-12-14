use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::gh_curve_surface::run_item;
use nodes::model::{Curve, NodeKind as K, Value};
use std::sync::Arc;

fn precise(points: &[[f64; 3]]) -> (Value, Arc<Curve>) {
    let geometry = CurveGeometry::nurbs(NurbsCurve::polyline(points.to_vec(), false).unwrap());
    let curve = Arc::new(Curve {
        points: points.to_vec(),
        closed: false,
        geometry: Some(geometry),
    });
    (Value::Curve(Arc::clone(&curve)), curve)
}

fn split(value: &Value, axis: f64, position: f64) -> Vec<Value> {
    run_item(
        K::CurveSplitByPlane,
        &[value, &Value::Number(axis), &Value::Number(position)],
        &|| false,
    )
    .unwrap()
}

fn assert_original(output: &[Value], original: &Arc<Curve>) {
    assert_eq!(output.len(), 1);
    let Value::Curve(curve) = &output[0] else {
        panic!("expected one curve, got {:?}", output[0]);
    };
    assert!(Arc::ptr_eq(original, curve));
    assert!(curve.geometry.is_some());
}

#[test]
fn endpoint_only_touches_preserve_exact_curve_on_both_sides() {
    // One endpoint on the plane, all other samples on one side.
    for points in [
        [[0., 0., 0.], [-1., 1., 0.], [-2., 0., 0.]],
        [[0., 0., 0.], [1., 1., 0.], [2., 0., 0.]],
    ] {
        let (value, original) = precise(&points);
        assert_original(&split(&value, 0., 0.), &original);
    }

    // Both endpoints on the plane, with the interior on one side.
    for points in [
        [[0., 0., 0.], [-1., 1., 0.], [0., 2., 0.]],
        [[0., 0., 0.], [1., 1., 0.], [0., 2., 0.]],
    ] {
        let (value, original) = precise(&points);
        assert_original(&split(&value, 0., 0.), &original);
    }
}

#[test]
fn endpoint_touch_does_not_hide_an_interior_crossing() {
    let (value, original) = precise(&[[0., 0., 0.], [-1., 0., 0.], [1., 0., 0.]]);
    let output = split(&value, 0., 0.);
    assert_eq!(output.len(), 2);
    for value in &output {
        let Value::Curve(curve) = value else {
            panic!("expected curve, got {value:?}");
        };
        assert!(!Arc::ptr_eq(&original, curve));
    }
}
