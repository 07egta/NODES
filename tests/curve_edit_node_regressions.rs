//! Node-level curve editing regressions. No kernel changes.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::model::{Curve, NodeKind as K, Value};
use std::sync::Arc;

fn exact(g: CurveGeometry, segments: usize) -> Value {
    Value::Curve(Arc::new(Curve {
        points: g.preview(segments, &|| false).unwrap(),
        closed: g.closed().unwrap(),
        geometry: Some(g),
    }))
}

fn polyline(points: Vec<[f64; 3]>, closed: bool) -> Value {
    exact(
        CurveGeometry::nurbs(NurbsCurve::polyline(points, closed).unwrap()),
        64,
    )
}

fn line(a: f64, b: f64) -> Value {
    polyline(vec![[a, 0., 0.], [b, 0., 0.]], false)
}

fn arc() -> Value {
    exact(
        CurveGeometry::arc(
            [0.; 3],
            [10., 0., 0.],
            [0., 10., 0.],
            0.,
            std::f64::consts::FRAC_PI_2,
        )
        .unwrap(),
        8,
    )
}

fn curve(v: &Value) -> &Arc<Curve> {
    match v {
        Value::Curve(c) => c,
        _ => panic!("expected curve"),
    }
}

fn geometry(v: &Value) -> &CurveGeometry {
    curve(v).geometry.as_ref().expect("exact curve")
}

fn near(a: [f64; 3], b: [f64; 3]) {
    assert!(
        a.iter().zip(b).all(|(x, y)| (*x - y).abs() < 1e-7),
        "{a:?} vs {b:?}"
    );
}

fn trim(v: &Value, a: f64, b: f64) -> Result<Vec<Value>, String> {
    nodes::gh_curve_surface::run_item(
        K::CurveTrimEnds,
        &[v, &Value::Number(a), &Value::Number(b)],
        &|| false,
    )
}

#[test]
fn trim_preserves_rational_arc_and_orientation() {
    let input = arc();
    let out = trim(&input, 2., 3.).unwrap();
    let g = geometry(&out[0]);
    near(
        g.point(0.).unwrap(),
        [10. * 0.2f64.cos(), 10. * 0.2f64.sin(), 0.],
    );
    let angle = std::f64::consts::FRAC_PI_2 - 0.3;
    near(
        g.point(1.).unwrap(),
        [10. * angle.cos(), 10. * angle.sin(), 0.],
    );
    assert_eq!(g.as_nurbs().unwrap().degree(), 2);
    assert!((g.length_value(&|| false).unwrap() - (5. * std::f64::consts::PI - 5.)).abs() < 1e-7);
    let rev = exact(geometry(&input).reversed(), 8);
    let out = trim(&rev, 3., 2.).unwrap();
    near(geometry(&out[0]).point(0.).unwrap(), g.point(1.).unwrap());
    near(geometry(&out[0]).point(1.).unwrap(), g.point(0.).unwrap());
}

#[test]
fn trim_rejects_invalid_lengths_and_preserves_noop() {
    let input = arc();
    assert!(Arc::ptr_eq(
        curve(&input),
        curve(&trim(&input, 0., 0.).unwrap()[0])
    ));
    assert!(trim(&input, -1., 0.).is_err());
    assert!(trim(&input, 10., 10.).is_err());
    assert!(trim(&input, f64::NAN, 0.).is_err());
    assert!(
        nodes::gh_curve_surface::run_item(
            K::CurveTrimEnds,
            &[&input, &Value::Number(1.), &Value::Number(1.)],
            &|| true,
        )
        .is_err()
    );
    let tiny = line(0., 1e-10);
    let out = trim(&tiny, 2e-11, 3e-11).unwrap();
    assert!(geometry(&out[0]).length_value(&|| false).unwrap() > 0.);
}

#[test]
fn trim_degree_one_uses_real_knots_not_display_samples() {
    let input = polyline(vec![[0., 0., 0.], [10., 0., 0.], [10., 10., 0.]], false);
    let out = trim(&input, 2., 3.).unwrap();
    let c = curve(&out[0]);
    assert_eq!(c.points.len(), 3);
    near(c.points[0], [2., 0., 0.]);
    near(c.points[1], [10., 0., 0.]);
    near(c.points[2], [10., 7., 0.]);
}

#[test]
fn closed_trim_remains_closed_only_for_noop() {
    let input = polyline(
        vec![[0., 0., 0.], [10., 0., 0.], [10., 10., 0.], [0., 10., 0.]],
        true,
    );
    assert!(curve(&trim(&input, 0., 0.).unwrap()[0]).closed);
    let out = trim(&input, 1., 1.).unwrap();
    assert!(!curve(&out[0]).closed);
    near(geometry(&out[0]).point(0.).unwrap(), [1., 0., 0.]);
    near(geometry(&out[0]).point(1.).unwrap(), [0., 1., 0.]);
}

fn shatter(input: &[Value], cuts: &[Value], segments: f64) -> Result<Vec<Value>, String> {
    nodes::curve_nodes::run_list(
        K::CurveShatter,
        &[input, cuts, &[Value::Number(segments)]],
        &|| false,
    )
}

#[test]
fn shatter_noop_and_sorted_duplicate_cuts() {
    let input = arc();
    let src = [input.clone()];
    let endpoints = [Value::Number(1.), Value::Number(-0.), Value::Number(0.)];
    let out = shatter(&src, &endpoints, 8.).unwrap();
    assert!(Arc::ptr_eq(curve(&input), curve(&out[0])));
    let cuts = [
        Value::Number(0.75),
        Value::Number(0.25),
        Value::Number(0.25),
    ];
    let out = shatter(&src, &cuts, 8.).unwrap();
    assert_eq!(out.len(), 3);
    for (v, limits) in out.iter().zip([[0., 0.25], [0.25, 0.75], [0.75, 1.]]) {
        near(
            geometry(v).point(0.).unwrap(),
            geometry(&input).point(limits[0]).unwrap(),
        );
        near(
            geometry(v).point(1.).unwrap(),
            geometry(&input).point(limits[1]).unwrap(),
        );
    }
    assert!(nodes::curve_nodes::run_list(K::CurveShatter, &[&src], &|| false).is_err());
    assert!(shatter(&src, &[Value::Number(1.1)], 8.).is_err());
    assert!(shatter(&src, &cuts, 8.5).is_err());
    assert!(shatter(&[], &cuts, 8.).unwrap().is_empty());
}

fn explode(input: &Value) -> Result<Vec<Value>, String> {
    nodes::gh_gaps::run_item(K::CurveExplode, &[input], &|| false)
}

#[test]
fn explode_does_not_treat_preview_as_geometry() {
    let input = arc();
    let out = explode(&input).unwrap();
    assert_eq!(out.len(), 1);
    assert!(Arc::ptr_eq(curve(&input), curve(&out[0])));
    let input = line(0., 10.);
    let out = explode(&input).unwrap();
    assert_eq!(out.len(), 1);
    near(geometry(&out[0]).point(1.).unwrap(), [10., 0., 0.]);
    let tiny = Value::Curve(Arc::new(Curve {
        points: vec![[0.; 3], [1e-13, 0., 0.]],
        closed: false,
        geometry: None,
    }));
    assert_eq!(explode(&tiny).unwrap().len(), 1);
    let invalid = Value::Curve(Arc::new(Curve {
        points: vec![[0.; 3], [0.; 3]],
        closed: false,
        geometry: None,
    }));
    assert!(explode(&invalid).is_err());
}

#[test]
fn explode_uses_active_reversed_degree_one_intervals() {
    let input = polyline(vec![[0., 0., 0.], [10., 0., 0.], [10., 10., 0.]], false);
    let part = geometry(&input).subcurve(0.25, 0.75).unwrap().reversed();
    let rev = exact(part, 128);
    let out = explode(&rev).unwrap();
    assert_eq!(out.len(), 2);
    near(geometry(&out[0]).point(0.).unwrap(), [10., 5., 0.]);
    near(geometry(&out[0]).point(1.).unwrap(), [10., 0., 0.]);
    near(geometry(&out[1]).point(1.).unwrap(), [5., 0., 0.]);
}

fn join(input: &[Value], tolerance: f64) -> Result<Vec<Value>, String> {
    nodes::gh_gaps2::run_list(K::CurveJoin, &[input, &[Value::Number(tolerance)]], &|| {
        false
    })
}

#[test]
fn join_preserves_single_exact_curve_and_refuses_lossy_composite() {
    let input = arc();
    let a = [input.clone(), line(20., 30.)];
    let result = join(&a, 1e-6).unwrap();
    assert_eq!(result.len(), 2);
    assert!(Arc::ptr_eq(curve(&input), curve(&result[0])));
    // #988 refused this join; main's later join contract (gh_gaps2 unit test
    // endpoint_changes_remain_polylines...) joins it into a plain polyline.
    let a = [input, line(10., 20.)];
    let result = join(&a, 1e-6).unwrap();
    assert_eq!(result.len(), 1);
    assert!(curve(&result[0]).geometry.is_none());
    let a = [line(0., 10.), line(20., 10.)];
    let result = join(&a, 1e-6).unwrap();
    assert_eq!(result.len(), 1);
    // Main's indexed join (#2112) returns joined chains as plain polylines.
    let joined = &curve(&result[0]).points;
    near(joined[0], [0.; 3]);
    near(joined[joined.len() - 1], [20., 0., 0.]);
    assert!(join(&a, -0.1).is_err());
}

#[test]
fn zero_preview_offset_preserves_exact_shape() {
    let input = arc();
    let out = nodes::curve_nodes::run_item(
        K::CurveOffsetPreview,
        &[&input, &Value::Number(0.)],
        &|| false,
    )
    .unwrap();
    assert!(Arc::ptr_eq(curve(&input), curve(&out[0])));
}

#[test]
fn reverse_keeps_exact_curve_and_restores_original_after_two_calls() {
    let input = arc();
    let rev = nodes::curve_nodes::run_item(K::CurveReverse, &[&input], &|| false).unwrap();
    let back = nodes::curve_nodes::run_item(K::CurveReverse, &[&rev[0]], &|| false).unwrap();
    for t in [0., 0.25, 0.5, 1.] {
        near(
            geometry(&rev[0]).point(t).unwrap(),
            geometry(&input).point(1. - t).unwrap(),
        );
        near(
            geometry(&back[0]).point(t).unwrap(),
            geometry(&input).point(t).unwrap(),
        );
    }
}

fn fillet(input: &Value, radius: f64, steps: f64) -> Result<Vec<Value>, String> {
    nodes::gh_curve_surface::run_item(
        K::PolylineFillet,
        &[input, &Value::Number(radius), &Value::Number(steps)],
        &|| false,
    )
}

#[test]
fn polyline_fillet_rejects_smooth_and_invalid_settings() {
    assert!(fillet(&arc(), 1., 8.).is_err());
    let input = line(0., 10.);
    for (radius, steps) in [(-1., 8.), (1., 0.), (1., 1.5), (1., 65.)] {
        assert!(fillet(&input, radius, steps).is_err());
    }
    let elbow = polyline(vec![[0., 0., 0.], [10., 0., 0.], [10., 10., 0.]], false);
    let out = fillet(&elbow, 2., 8.).unwrap();
    assert_eq!(curve(&out[0]).points.len(), 11);
}

#[test]
fn rebuild_rejects_noninteger_and_invalid_counts() {
    let input = arc();
    for (count, degree) in [(4.5, 2.), (4., 1.5), (3., 3.), (129., 3.), (4., -1.)] {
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
