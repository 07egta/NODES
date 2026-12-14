use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::gh_curve_surface::run_item;
use nodes::model::{Curve, NodeKind, Value};
use std::f64::consts::FRAC_1_SQRT_2;
use std::sync::Arc;

type Point = [f64; 3];

fn exact(geometry: CurveGeometry) -> Value {
    Value::Curve(Arc::new(Curve {
        points: geometry.preview(8, &|| false).unwrap(),
        closed: geometry.closed().unwrap(),
        geometry: Some(geometry),
    }))
}

fn extend(input: &Value, start: f64, end: f64) -> Result<Vec<Value>, String> {
    run_item(
        NodeKind::CurveExtend,
        &[input, &Value::Number(start), &Value::Number(end)],
        &|| false,
    )
}

fn result_curve(values: &[Value]) -> &Curve {
    let [Value::Curve(curve)] = values else {
        panic!("expected exactly one curve");
    };
    curve
}

fn near(actual: Point, expected: Point, tolerance: f64) {
    for (x, y) in actual.into_iter().zip(expected) {
        assert!((x - y).abs() <= tolerance, "{actual:?} != {expected:?}");
    }
}

fn normalized_delta(a: Point, b: Point) -> Point {
    let d = std::array::from_fn::<_, 3, _>(|i| b[i] - a[i]);
    let magnitude = d.iter().map(|x| x * x).sum::<f64>().sqrt();
    d.map(|x| x / magnitude)
}

fn quarter() -> CurveGeometry {
    // Analytic rational quadratic for a radius-20 quarter circle.
    CurveGeometry::nurbs(
        NurbsCurve::new(
            2,
            vec![[20., 0., 0.], [20., 20., 0.], [0., 20., 0.]],
            vec![1., FRAC_1_SQRT_2, 1.],
            vec![0., 0., 0., 1., 1., 1.],
        )
        .unwrap(),
    )
}

fn quarter_point(t: f64) -> Point {
    let a = (1. - t) * (1. - t);
    let b = 2. * t * (1. - t) * FRAC_1_SQRT_2;
    let c = t * t;
    [20. * (a + b) / (a + b + c), 20. * (b + c) / (a + b + c), 0.]
}

#[test]
fn rational_arc_retains_its_native_interval_and_g1_joins() {
    for reverse in [false, true] {
        let geometry = if reverse {
            quarter().reversed()
        } else {
            quarter()
        };
        let input = exact(geometry);
        let output = extend(&input, 3., 7.).unwrap();
        let curve = result_curve(&output);
        assert!(!curve.closed);
        let geometry = curve.geometry.as_ref().unwrap();
        let [lo, hi] = geometry.domain();
        let native_to_u = |t: f64| (t - lo) / (hi - lo);
        let expected = if reverse {
            [[-3., 20., 0.], [20., -7., 0.]]
        } else {
            [[20., -3., 0.], [-7., 20., 0.]]
        };
        near(geometry.point(0.).unwrap(), expected[0], 1e-10);
        near(geometry.point(1.).unwrap(), expected[1], 1e-10);
        // Check analytical points between, not merely the original preview vertices.
        for i in 0..=97 {
            let t = f64::from(i) / 97.;
            near(
                geometry.point(native_to_u(t)).unwrap(),
                quarter_point(t),
                1e-10,
            );
        }
        // Finite differences from both sides of each join independently test G1.
        let eps = 1e-7;
        for (native, tangent) in [(0., [0., 1., 0.]), (1., [-1., 0., 0.])] {
            let expected = if reverse {
                tangent.map(|x| -x)
            } else {
                tangent
            };
            let u = native_to_u(native);
            let p = geometry.point(u).unwrap();
            near(
                normalized_delta(geometry.point(u - eps).unwrap(), p),
                expected,
                1e-5,
            );
            near(
                normalized_delta(p, geometry.point(u + eps).unwrap()),
                expected,
                1e-5,
            );
        }
    }
}

#[test]
fn single_ended_extension_keeps_the_other_end_and_circle_interior() {
    let input = exact(quarter());
    for (start, end, expected) in [
        (4., 0., [[20., -4., 0.], [0., 20., 0.]]),
        (0., 6., [[20., 0., 0.], [-6., 20., 0.]]),
    ] {
        let out = extend(&input, start, end).unwrap();
        let geometry = result_curve(&out).geometry.as_ref().unwrap();
        let [a, b] = geometry.domain();
        near(geometry.point(0.).unwrap(), expected[0], 1e-10);
        near(geometry.point(1.).unwrap(), expected[1], 1e-10);
        near(
            geometry.point((0.5 - a) / (b - a)).unwrap(),
            quarter_point(0.5),
            1e-10,
        );
    }
}

#[test]
fn legacy_three_dimensional_polyline_keeps_every_original_vertex() {
    let original = [[2., 3., 4.], [5., 7., 4.], [5., 7., 9.]];
    let input = Value::Curve(Arc::new(Curve {
        points: original.to_vec(),
        closed: false,
        geometry: None,
    }));
    let output = extend(&input, 10., 2.).unwrap();
    let curve = result_curve(&output);
    assert_eq!(curve.points.len(), 5);
    near(curve.points[0], [-4., -5., 4.], 1e-10);
    assert_eq!(&curve.points[1..4], &original);
    near(curve.points[4], [5., 7., 11.], 1e-10);
}

#[test]
fn zero_extension_preserves_exact_trimmed_value_and_invalid_lengths_are_rejected() {
    let input = exact(quarter().subcurve(0.125, 0.875).unwrap());
    assert_eq!(extend(&input, 0., 0.).unwrap(), vec![input.clone()]);
    assert!(extend(&input, -1., 0.).is_err());
    assert!(extend(&input, 0., f64::NAN).is_err());
    assert!(extend(&input, 1., 0.).is_err());
}

#[test]
fn closed_curve_cannot_be_extended() {
    let input = exact(CurveGeometry::circle([0.; 3], [0., 0., 1.], 20.).unwrap());
    assert!(extend(&input, 2., 3.).is_err());
}
