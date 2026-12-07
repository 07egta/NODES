//! Regression tests for the opt-in planar contour containment node.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::gh_curve_surface::run_item;
use nodes::model::{Curve, NodeKind, Value};
use std::sync::Arc;

fn poly(points: Vec<[f64; 3]>) -> Value {
    Value::Curve(Arc::new(Curve {
        points,
        closed: true,
        geometry: None,
    }))
}

fn locate(c: &Value, p: [f64; 3], mode: f64, tol: f64) -> Result<f64, String> {
    let output = run_item(
        NodeKind::PointInCurve,
        &[c, &Value::Point(p), &Value::Number(mode), &Value::Number(tol)],
        &|| false,
    )?;
    output[0].number()
}

fn square() -> Vec<[f64; 3]> {
    vec![[0., 0., 0.], [10., 0., 0.], [10., 10., 0.], [0., 10., 0.]]
}

#[test]
fn old_xy_default_still_ignores_z() {
    let c = poly(square());
    let p = Value::Point([5., 5., 25.]);
    let result = run_item(NodeKind::PointInCurve, &[&c, &p], &|| false).unwrap();
    assert_eq!(result[0].number().unwrap(), 2.);
    assert_eq!(locate(&c, [5., 5., 25.], 0., 0.001).unwrap(), 2.);
    assert_eq!(locate(&c, [5., 5., 25.], 1., 0.001).unwrap(), 0.);
}

#[test]
fn vertical_and_oblique_planes_and_reversed_boundaries() {
    for transform in [
        (|p: [f64; 3]| [7., p[0], p[1]]) as fn([f64; 3]) -> [f64; 3],
        |p: [f64; 3]| [100. + 0.6 * p[0], 200. + 0.8 * p[0], 300. + p[1]],
    ] {
        let mut points: Vec<_> = square().into_iter().map(transform).collect();
        for _ in 0..2 {
            let c = poly(points.clone());
            for (p, expected) in [
                ([5., 5., 0.], 2.),
                ([12., 5., 0.], 0.),
                ([10., 5., 0.], 1.),
                ([0., 0., 0.], 1.),
            ] {
                assert_eq!(locate(&c, transform(p), 1., 1e-6).unwrap(), expected);
                assert_eq!(locate(&c, transform(p), 2., 1e-6).unwrap(), expected);
            }
            points.reverse();
        }
    }
}

#[test]
fn self_crossing_and_double_winding() {
    let bow = poly(vec![[0., 0., 0.], [10., 10., 0.], [0., 10., 0.], [10., 0., 0.]]);
    for (p, expected) in [
        ([5., 2., 0.], 2.),
        ([5., 8., 0.], 2.),
        ([1., 5., 0.], 0.),
        ([5., 5., 0.], 1.),
    ] {
        assert_eq!(locate(&bow, p, 1., 1e-6).unwrap(), expected);
    }
    let mut twice = square();
    twice.extend(square());
    let c = poly(twice);
    assert_eq!(locate(&c, [5., 5., 0.], 1., 1e-6).unwrap(), 0.);
    assert_eq!(locate(&c, [5., 5., 0.], 2., 1e-6).unwrap(), 2.);
    assert_eq!(locate(&c, [10., 5., 0.], 1., 1e-6).unwrap(), 1.);
    let mut retraced = square();
    retraced.extend([[0., 0., 0.], [0., 10., 0.], [10., 10., 0.], [10., 0., 0.]]);
    assert_eq!(locate(&poly(retraced), [5., 5., 0.], 2., 1e-6).unwrap(), 0.);
}

#[test]
fn translated_manufacturing_slot_uses_absolute_tolerance() {
    let t = 1e9;
    let c = poly(vec![
        [t, t, 0.],
        [t + 120., t, 0.],
        [t + 120., t + 0.01, 0.],
        [t, t + 0.01, 0.],
    ]);
    for (p, expected) in [
        ([t + 60., t + 0.005, 0.], 2.),
        ([t + 60., t - 0.00005, 0.], 1.),
        ([t + 60., t - 0.0002, 0.], 0.),
        ([t + 60., t + 0.005, 0.0002], 0.),
    ] {
        assert_eq!(locate(&c, p, 1., 0.0001).unwrap(), expected);
    }
}

#[test]
fn native_degree_one_path_overrides_stale_preview() {
    let geometry = CurveGeometry::nurbs(NurbsCurve::polyline(square(), true).unwrap());
    let c = Value::Curve(Arc::new(Curve {
        points: vec![[100., 100., 0.], [101., 100., 0.], [101., 101., 0.]],
        closed: true,
        geometry: Some(geometry),
    }));
    assert_eq!(locate(&c, [5., 5., 0.], 1., 1e-6).unwrap(), 2.);
    assert_eq!(locate(&c, [100., 100., 0.], 1., 1e-6).unwrap(), 0.);
}

#[test]
fn native_seam_gap_is_bounded_by_the_given_tolerance() {
    let points = vec![
        [0., 0., 0.],
        [10., 0., 0.],
        [10., 10., 0.],
        [0., 10., 0.],
        [0., 0.00005, 0.],
    ];
    let geometry = CurveGeometry::nurbs(NurbsCurve::polyline(points.clone(), false).unwrap());
    let c = Value::Curve(Arc::new(Curve {
        points,
        closed: true,
        geometry: Some(geometry),
    }));
    assert!(locate(&c, [5., 5., 0.], 1., 0.00001).is_err());
    assert_eq!(locate(&c, [5., 5., 0.], 1., 0.0001).unwrap(), 2.);
}

#[test]
fn rejects_unreliable_geometry_invalid_modes_and_cancellation() {
    let mut bent = square();
    bent[2][2] = 1.;
    assert!(locate(&poly(bent), [5., 5., 0.], 1., 1e-6).is_err());
    let line = poly(vec![[0., 0., 0.], [5., 5., 0.], [10., 10., 0.]]);
    assert!(locate(&line, [5., 5., 0.], 1., 1e-6).is_err());
    let c = poly(square());
    assert!(locate(&c, [f64::NAN, 0., 0.], 1., 1e-6).is_err());
    assert!(locate(&c, [5., 5., 0.], 1., -1.).is_err());
    assert!(locate(&c, [5., 5., 0.], 3., 1e-6).is_err());
    let circle = Value::Curve(Arc::new(Curve {
        points: square(),
        closed: true,
        geometry: Some(CurveGeometry::circle([0., 0., 0.], [0., 0., 1.], 5.).unwrap()),
    }));
    assert!(locate(&circle, [0., 0., 0.], 1., 1e-6).is_err());
    assert!(
        run_item(
            NodeKind::PointInCurve,
            &[&c, &Value::Point([5., 5., 0.]), &Value::Number(1.), &Value::Number(1e-6)],
            &|| true,
        )
        .is_err()
    );
}
