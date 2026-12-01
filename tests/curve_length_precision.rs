//! Regression for rational linear arc length: no quadrature of singularly concentrated speed.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::curve_nodes;
use nodes::kernel_bridge;
use nodes::model::{NodeKind, Value};
use std::f64::consts::{FRAC_1_SQRT_2, TAU};
use std::sync::Arc;

fn near(a: f64, b: f64, tolerance: f64) {
    assert!((a - b).abs() <= tolerance, "{a} != {b} (tol {tolerance})");
}

fn rational_line(weights: [f64; 2]) -> CurveGeometry {
    CurveGeometry::nurbs(
        NurbsCurve::new(
            1,
            vec![[0.; 3], [1., 0., 0.]],
            weights.to_vec(),
            vec![0., 0., 1., 1.],
        )
        .unwrap(),
    )
}

#[test]
fn extreme_positive_weights_do_not_hide_line_length() {
    for weights in [[1., 1e-12], [1e-12, 1.], [1., 1.]] {
        let g = rational_line(weights);
        let table = g.length_table(&|| false).unwrap();
        near(table.total(), 1., 1e-14);
        for f in [0.125, 0.5, 0.875] {
            let expected = f * weights[0] / ((1. - f) * weights[1] + f * weights[0]);
            let t = table.parameter(&g, f, &|| false).unwrap();
            near(t, expected, 2e-15);
        }
        assert!(table.parameter(&g, 0.5, &|| true).is_err());
    }
}

#[test]
fn linear_lengths_follow_trimmed_and_reversed_rational_spans() {
    let g = rational_line([0.25, 1.]);
    let g = g.subcurve(0.2, 0.8).unwrap().reversed();
    let a = g.point(0.).unwrap()[0];
    let b = g.point(1.).unwrap()[0];
    let table = g.length_table(&|| false).unwrap();
    near(table.total(), a - b, 1e-14);
    for f in [0., 0.25, 0.5, 0.75, 1.] {
        let t = table.parameter(&g, f * table.total(), &|| false).unwrap();
        near(g.point(t).unwrap()[0], a + f * (b - a), 1e-13);
    }
}

#[test]
fn polyline_length_and_inverse_follow_native_knot_spans() {
    let g = CurveGeometry::nurbs(
        NurbsCurve::new(
            1,
            vec![[0.; 3], [3., 0., 0.], [3., 4., 0.]],
            vec![1., 2., 4.],
            vec![0., 0., 0.125, 1., 1.],
        )
        .unwrap(),
    );
    let table = g.length_table(&|| false).unwrap();
    near(table.total(), 7., 1e-14);
    let t = table.parameter(&g, 3., &|| false).unwrap();
    near(t, 0.125, 1e-14);
    let t = table.parameter(&g, 5., &|| false).unwrap();
    near(g.point(t).unwrap()[1], 2., 1e-13);
    let reversed = g.reversed();
    let table = reversed.length_table(&|| false).unwrap();
    near(table.total(), 7., 1e-14);
    let t = table.parameter(&reversed, 2., &|| false).unwrap();
    near(reversed.point(t).unwrap()[1], 2., 1e-13);
}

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
