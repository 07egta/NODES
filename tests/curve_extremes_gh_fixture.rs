//! GH1 Curve > Analysis > Extremes fixtures.
//! Public contract: curve + plane -> Highest (H), Lowest (L), both points.
//! NODES currently selects one of these (modes 0/1) or an extended normalized
//! parameter (modes 2/3). This is NOT a GH1 multi-output parity assertion.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::curve_nodes::run_item;
use nodes::model::{Curve, DataType, NodeKind, Value};
use std::sync::Arc;

fn poly(points: &[[f64; 3]]) -> Value {
    Value::Curve(Arc::new(Curve {
        points: points.to_vec(),
        closed: false,
        geometry: None,
    }))
}

fn nurbs(points: Vec<[f64; 3]>, degree: usize) -> Value {
    let geometry = CurveGeometry::nurbs(NurbsCurve::uniform(points, degree, false).unwrap());
    let points = geometry.preview(96, &|| false).unwrap();
    Value::Curve(Arc::new(Curve {
        points,
        closed: false,
        geometry: Some(geometry),
    }))
}

fn extreme(curve: &Value, direction: [f64; 3], mode: f64) -> Result<Value, String> {
    let args = [
        curve.clone(),
        Value::Point([37., -21., 9.]),
        Value::Point(direction),
        Value::Number(mode),
    ];
    let refs: Vec<&Value> = args.iter().collect();
    let output = run_item(NodeKind::CurveExtremes, &refs, &|| false)?;
    assert_eq!(output.len(), 1);
    Ok(output.into_iter().next().unwrap())
}

fn point(v: Value, expected: [f64; 3]) {
    match v {
        Value::Point(actual) => {
            for k in 0..3 {
                assert!(
                    (actual[k] - expected[k]).abs() < 1e-9,
                    "axis {k}: actual={actual:?} expected={expected:?}"
                );
            }
        }
        other => panic!("expected point, got {other:?}"),
    }
}
fn parameter(v: Value, expected: f64) {
    match v {
        Value::Number(t) => assert!(
            (t - expected).abs() < 1e-9,
            "actual={t} expected={expected}"
        ),
        other => panic!("expected parameter, got {other:?}"),
    }
}

#[test]
fn public_gh_contract_is_documented_without_fabricating_parameter_outputs() {
    let spec = NodeKind::CurveExtremes.spec();
    assert!(NodeKind::all().contains(&NodeKind::CurveExtremes));
    assert_eq!(spec.inputs.len(), 4); // NODES plane representation + mode
    assert_eq!(spec.output, DataType::Any); // point or extension parameter
    assert!(spec.description.contains("mode=2/3"));
    assert!(spec.description.contains("Grasshopper 1"));
}

#[test]
fn line_extrema_and_normal_reversal() {
    let line = poly(&[[0., 0., -2.], [4., 0., 6.]]);
    point(extreme(&line, [0., 0., 1.], 0.).unwrap(), [4., 0., 6.]);
    point(extreme(&line, [0., 0., 1.], 1.).unwrap(), [0., 0., -2.]);
    parameter(extreme(&line, [0., 0., 1.], 2.).unwrap(), 1.);
    parameter(extreme(&line, [0., 0., 1.], 3.).unwrap(), 0.);
    point(extreme(&line, [0., 0., -5.], 0.).unwrap(), [0., 0., -2.]);
    point(extreme(&line, [0., 0., -5.], 1.).unwrap(), [4., 0., 6.]);
}

#[test]
fn multiple_equal_maxima_choose_first_curve_parameter() {
    let wave = poly(&[
        [0., 0., 0.],
        [1., 0., 3.],
        [2., 0., 0.],
        [3., 0., 3.],
        [4., 0., -1.],
    ]);
    point(extreme(&wave, [0., 0., 1.], 0.).unwrap(), [1., 0., 3.]);
    point(extreme(&wave, [0., 0., 1.], 1.).unwrap(), [4., 0., -1.]);
    parameter(extreme(&wave, [0., 0., 1.], 2.).unwrap(), 0.25);
}

#[test]
fn flat_curve_and_flat_plateau_select_earliest_parameter() {
    let flat = poly(&[[0., 0., 7.], [2., 0., 7.]]);
    point(extreme(&flat, [0., 0., 1.], 0.).unwrap(), [0., 0., 7.]);
    point(extreme(&flat, [0., 0., 1.], 1.).unwrap(), [0., 0., 7.]);
    parameter(extreme(&flat, [0., 0., 1.], 2.).unwrap(), 0.);
    parameter(extreme(&flat, [0., 0., 1.], 3.).unwrap(), 0.);
    let plateau = poly(&[[0., 0., 0.], [1., 0., 5.], [2., 0., 5.], [3., 0., 1.]]);
    point(extreme(&plateau, [0., 0., 1.], 0.).unwrap(), [1., 0., 5.]);
    parameter(extreme(&plateau, [0., 0., 1.], 2.).unwrap(), 1. / 3.);
}

#[test]
fn quadratic_interior_extremum_is_not_merely_a_control_point() {
    // Quadratic Bezier z = 2*(4)*t*(1-t) = 8t(1-t); maximum = 2 at t=1/2.
    let curve = nurbs(vec![[0., 0., 0.], [1., 0., 4.], [2., 0., 0.]], 2);
    point(extreme(&curve, [0., 0., 1.], 0.).unwrap(), [1., 0., 2.]);
    parameter(extreme(&curve, [0., 0., 1.], 2.).unwrap(), 0.5);
    point(extreme(&curve, [0., 0., 1.], 1.).unwrap(), [0., 0., 0.]);
}

#[test]
fn unsupported_circle_higher_order_invalid_normal_and_cancel_are_explicit() {
    // A rational quadratic circle must not silently degrade to its preview polyline.
    let circle = CurveGeometry::arc(
        [0., 0., 0.],
        [2., 0., 0.],
        [0., 2., 0.],
        0.,
        std::f64::consts::TAU,
    )
    .unwrap();
    let curve = Value::Curve(Arc::new(Curve {
        points: circle.preview(64, &|| false).unwrap(),
        closed: true,
        geometry: Some(circle),
    }));
    assert!(
        extreme(&curve, [0., 1., 0.], 0.)
            .unwrap_err()
            .contains("有理NURBS")
    );
    let cubic = nurbs(
        vec![[0., 0., 0.], [1., 1., 5.], [2., 1., 3.], [3., 0., 0.]],
        3,
    );
    assert!(
        extreme(&cubic, [0., 0., 1.], 0.)
            .unwrap_err()
            .contains("3次以上")
    );
    assert!(extreme(&cubic, [0., 0., 0.], 0.).is_err());
    let line = poly(&[[0., 0., 0.], [1., 0., 1.]]);
    let args = [
        line,
        Value::Point([0.; 3]),
        Value::Point([0., 0., 1.]),
        Value::Number(0.),
    ];
    let refs = args.iter().collect::<Vec<_>>();
    assert!(
        run_item(NodeKind::CurveExtremes, &refs, &|| true)
            .unwrap_err()
            .contains("停止")
    );
}
