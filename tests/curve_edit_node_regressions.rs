use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::model::{Curve, NodeKind as K, Value};
use std::f64::consts::{FRAC_PI_2, TAU};
use std::sync::Arc;

fn value(gm: CurveGeometry, segments: usize) -> Value {
    Value::Curve(Arc::new(Curve {
        points: gm.preview(segments, &|| false).unwrap(),
        closed: gm.closed().unwrap(),
        geometry: Some(gm),
    }))
}

fn curve(v: &Value) -> &Arc<Curve> {
    match v {
        Value::Curve(c) => c,
        other => panic!("expected curve, got {other:?}"),
    }
}

fn legacy(points: Vec<[f64; 3]>) -> Value {
    Value::Curve(Arc::new(Curve {
        points,
        closed: false,
        geometry: None,
    }))
}

fn arc(sweep: f64) -> Value {
    value(
        CurveGeometry::arc([0.; 3], [10., 0., 0.], [0., 10., 0.], 0., sweep).unwrap(),
        8,
    )
}

fn edit(kind: K, args: &[&Value]) -> Result<Vec<Value>, String> {
    nodes::gh_curve_surface::run_item(kind, args, &|| false)
}

fn near(a: [f64; 3], b: [f64; 3]) {
    assert!(
        a.iter().zip(b).all(|(x, y)| (*x - y).abs() < 1e-8),
        "{a:?} != {b:?}"
    );
}

#[test]
fn trim_uses_arc_length_and_retains_the_analytic_basis() {
    let input = arc(FRAC_PI_2);
    let result = edit(
        K::CurveTrimEnds,
        &[&input, &Value::Number(1.), &Value::Number(2.)],
    )
    .unwrap();
    let gm = curve(&result[0]).geometry.as_ref().unwrap();
    near(
        gm.point(0.).unwrap(),
        [10. * 0.1_f64.cos(), 10. * 0.1_f64.sin(), 0.],
    );
    let end = FRAC_PI_2 - 0.2;
    near(
        gm.point(1.).unwrap(),
        [10. * end.cos(), 10. * end.sin(), 0.],
    );
    assert!((gm.length_value(&|| false).unwrap() - (10. * FRAC_PI_2 - 3.)).abs() < 1e-8);
    assert!(!curve(&result[0]).closed);
}

#[test]
fn trim_and_offset_zero_preserve_the_original_closed_curve() {
    let input = arc(TAU);
    let zero = Value::Number(-0.);
    let trimmed = edit(K::CurveTrimEnds, &[&input, &zero, &zero]).unwrap();
    let offset =
        nodes::curve_nodes::run_item(K::CurveOffsetPreview, &[&input, &zero], &|| false).unwrap();
    assert!(Arc::ptr_eq(curve(&input), curve(&trimmed[0])));
    assert!(Arc::ptr_eq(curve(&input), curve(&offset[0])));
}

#[test]
fn trim_rejects_negative_overlapping_and_degenerate_lengths() {
    let line = legacy(vec![[0.; 3], [10., 0., 0.]]);
    for (a, b) in [(-1., 0.), (0., -1.), (6., 4.), (0., 11.), (f64::NAN, 0.)] {
        assert!(
            edit(
                K::CurveTrimEnds,
                &[&line, &Value::Number(a), &Value::Number(b)],
            )
            .is_err()
        );
    }
    let degenerate = legacy(vec![[0.; 3], [0.; 3]]);
    assert!(
        edit(
            K::CurveTrimEnds,
            &[&degenerate, &Value::Number(1.), &Value::Number(0.)],
        )
        .is_err()
    );
}

#[test]
fn explode_uses_actual_segments_and_preserves_smooth_geometry() {
    let input = value(
        CurveGeometry::nurbs(
            NurbsCurve::polyline(vec![[0.; 3], [2., 0., 0.], [2., 3., 0.]], false).unwrap(),
        ),
        96,
    );
    let pieces = nodes::gh_gaps::run_item(K::CurveExplode, &[&input], &|| false).unwrap();
    assert_eq!(pieces.len(), 2);
    for (piece, endpoints) in pieces
        .iter()
        .zip([[[0.; 3], [2., 0., 0.]], [[2., 0., 0.], [2., 3., 0.]]])
    {
        let gm = curve(piece).geometry.as_ref().unwrap();
        near(gm.point(0.).unwrap(), endpoints[0]);
        near(gm.point(1.).unwrap(), endpoints[1]);
    }
    let smooth = arc(FRAC_PI_2);
    let pieces = nodes::gh_gaps::run_item(K::CurveExplode, &[&smooth], &|| false).unwrap();
    assert_eq!(pieces.len(), 1);
    assert!(Arc::ptr_eq(curve(&smooth), curve(&pieces[0])));
    let degenerate = legacy(vec![[0.; 3], [0.; 3]]);
    assert!(nodes::gh_gaps::run_item(K::CurveExplode, &[&degenerate], &|| false).is_err());
}

#[test]
fn fillet_validates_arguments_and_ignores_preview_only_vertices() {
    let points = vec![[0.; 3], [10., 0., 0.], [10., 10., 0.]];
    let exact = value(
        CurveGeometry::nurbs(NurbsCurve::polyline(points.clone(), false).unwrap()),
        96,
    );
    let plain = legacy(points);
    let r = Value::Number(2.);
    let steps = Value::Number(8.);
    let a = edit(K::PolylineFillet, &[&exact, &r, &steps]).unwrap();
    let b = edit(K::PolylineFillet, &[&plain, &r, &steps]).unwrap();
    assert_eq!(curve(&a[0]).points.len(), curve(&b[0]).points.len());
    for (p, q) in curve(&a[0]).points.iter().zip(&curve(&b[0]).points) {
        near(*p, *q);
    }
    for (radius, count) in [(-1., 8.), (1., 0.), (1., 1.5), (1., 65.)] {
        assert!(
            edit(
                K::PolylineFillet,
                &[&plain, &Value::Number(radius), &Value::Number(count)],
            )
            .is_err()
        );
    }
    assert!(edit(K::PolylineFillet, &[&arc(FRAC_PI_2), &r, &steps]).is_err());
}

#[test]
fn join_reports_invalid_curves_instead_of_dropping_them() {
    let a = legacy(vec![[0.; 3], [1., 0., 0.]]);
    let b = legacy(vec![[1., 0., 0.], [2., 0., 0.]]);
    let inputs = [a, b];
    let valid = [Value::Number(0.)];
    let result = nodes::gh_gaps2::run_list(K::CurveJoin, &[&inputs, &valid], &|| false).unwrap();
    assert_eq!(result.len(), 1);
    assert_eq!(curve(&result[0]).points.len(), 3);
    let negative = [Value::Number(-1.)];
    assert!(nodes::gh_gaps2::run_list(K::CurveJoin, &[&inputs, &negative], &|| false).is_err());
    let invalid = [inputs[0].clone(), legacy(vec![[0.; 3]])];
    assert!(nodes::gh_gaps2::run_list(K::CurveJoin, &[&invalid, &valid], &|| false).is_err());
}

#[test]
fn shatter_checks_missing_parameters_and_preview_counts() {
    let input = [arc(FRAC_PI_2)];
    let params = [Value::Number(0.5), Value::Number(0.5), Value::Number(-0.)];
    let segments = [Value::Number(8.)];
    let result =
        nodes::curve_nodes::run_list(K::CurveShatter, &[&input, &params, &segments], &|| false)
            .unwrap();
    assert_eq!(result.len(), 2);
    let first = curve(&result[0]).geometry.as_ref().unwrap();
    let second = curve(&result[1]).geometry.as_ref().unwrap();
    near(first.point(1.).unwrap(), second.point(0.).unwrap());
    assert!(nodes::curve_nodes::run_list(K::CurveShatter, &[&input], &|| false).is_err());
    let bad_segments = [Value::Number(2.5)];
    assert!(
        nodes::curve_nodes::run_list(K::CurveShatter, &[&input, &params, &bad_segments], &|| {
            false
        },)
        .is_err()
    );
    assert!(
        nodes::curve_nodes::run_item(
            K::CurveSubcurve,
            &[
                &input[0],
                &Value::Number(0.),
                &Value::Number(1.),
                &bad_segments[0]
            ],
            &|| false,
        )
        .is_err()
    );
}

#[test]
fn rebuild_refuses_fractional_or_impossible_counts() {
    let input = arc(FRAC_PI_2);
    for (count, degree) in [(5.5, 2.), (5., 2.5), (3., 3.), (129., 2.), (5., -1.)] {
        assert!(
            nodes::nurbs_nodes::run(
                K::ExactRebuildCurve,
                &[&input, &Value::Number(count), &Value::Number(degree)],
                &|| false,
            )
            .is_err()
        );
    }
}
