use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::curve_nodes;
use nodes::kernel_bridge;
use nodes::model::{NodeKind, Value};
use std::f64::consts::{FRAC_1_SQRT_2, TAU};
use std::sync::Arc;

fn marks(nurbs: NurbsCurve, step: f64) -> Vec<[f64; 3]> {
    let geometry = CurveGeometry::nurbs(nurbs);
    let curve = Value::Curve(Arc::new(
        kernel_bridge::curve_value(geometry, &|| false).unwrap(),
    ));
    curve_nodes::run_item(
        NodeKind::CurveDivideLength,
        &[&curve, &Value::Number(step)],
        &|| false,
    )
    .unwrap()
    .into_iter()
    .map(|value| match value {
        Value::Point(point) => point,
        _ => panic!("expected a point, got {value:?}"),
    })
    .collect()
}

fn line_marks(length: f64, step: f64) -> Vec<[f64; 3]> {
    marks(
        NurbsCurve::polyline(vec![[0.; 3], [length, 0., 0.]], false).unwrap(),
        step,
    )
}

#[test]
fn exact_decimal_intervals_mark_the_open_end_once() {
    for (len, step, count) in [(4.2, 1.4, 3), (8.4, 1.2, 7)] {
        let points = line_marks(len, step);
        assert_eq!(points.len(), count + 1, "{points:?}");
        assert_eq!(points[0], [0.; 3]);
        assert_eq!(points[count], [len, 0., 0.]);
    }
}

#[test]
fn nearby_real_remainder_is_preserved() {
    let points = line_marks(4.200_000_1, 1.4);
    assert_eq!(points.len(), 5);
    assert_eq!(points[4][0], 4.200_000_1);
    assert!((points[3][0] - 4.2).abs() < 1e-12);
    assert_eq!(line_marks(1., 1.4).len(), 2);
}

#[test]
fn closed_curve_does_not_repeat_its_seam_mark() {
    let points = marks(
        NurbsCurve::polyline(
            vec![[0., 0., 0.], [2.1, 0., 0.], [2.1, 2.1, 0.], [0., 2.1, 0.]],
            true,
        )
        .unwrap(),
        1.2,
    );
    assert_eq!(points.len(), 7, "{points:?}");
    assert_eq!(points[0], [0.; 3]);
    assert_ne!(points[6], points[0]);
}

#[test]
fn rational_arc_matches_independent_arc_length_oracle() {
    let radius = 4.;
    let curve = NurbsCurve::new(
        2,
        vec![[radius, 0., 0.], [radius, radius, 0.], [0., radius, 0.]],
        vec![1., FRAC_1_SQRT_2, 1.],
        vec![0., 0., 0., 1., 1., 1.],
    )
    .unwrap();
    let points = marks(curve, 1.1);
    assert_eq!(points.len(), 7);
    for (point, distance) in points.iter().zip([0., 1.1, 2.2, 3.3, 4.4, 5.5, TAU]) {
        let angle = distance / radius;
        assert!((point[0] - radius * angle.cos()).abs() < 1e-9);
        assert!((point[1] - radius * angle.sin()).abs() < 1e-9);
        assert_eq!(point[2], 0.);
    }
}
