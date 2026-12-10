//! Analytic micro-scale regressions for the existing sampled Curve–Plane node.
//! The crossing predicate and point-only port contract are unchanged here.
//! Ordinary tangent/contact/overlap semantics are separately owned by PR #535.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::gh_curve_surface::run_item;
use nodes::model::{Curve, NodeKind as K, Value};
use std::sync::Arc;

type P = [f64; 3];

fn poly(points: &[P], closed: bool) -> Value {
    Value::Curve(Arc::new(Curve {
        points: points.to_vec(),
        closed,
        geometry: None,
    }))
}

fn hits(curve: &Value, axis: usize, position: f64) -> Result<Vec<P>, String> {
    let axis = Value::Number(axis as f64);
    let position = Value::Number(position);
    let result = run_item(K::CurvePlaneIntersect, &[curve, &axis, &position], &|| {
        false
    })?;
    Ok(result
        .into_iter()
        .map(|value| match value {
            Value::Point(p) => p,
            other => panic!("expected a point, got {other:?}"),
        })
        .collect())
}

#[test]
fn short_transverse_segment_crosses_all_axes_in_both_directions() {
    let d = 2_f64.powi(-36);
    for axis in 0..3 {
        for sign in [-1., 1.] {
            let mut a = [0.; 3];
            let mut b = [0.; 3];
            let mut p = [0.; 3];
            a[axis] = 0.25 - sign * d;
            b[axis] = 0.25 + sign * d;
            p[axis] = 0.25;
            assert_eq!(hits(&poly(&[a, b], false), axis, 0.25).unwrap(), [p]);
        }
    }
}

#[test]
fn two_close_crossings_are_distinct_and_ordered() {
    let d = 2_f64.powi(-36);
    let mut points = [[-d, 0., 0.], [d, 0., 0.], [-d, 4. * d, 0.], [-1., 1., 0.]];
    let mut expected = [[0., 0., 0.], [0., 2. * d, 0.]];
    assert_eq!(hits(&poly(&points, false), 0, 0.).unwrap(), expected);
    points.reverse();
    expected.reverse();
    assert_eq!(hits(&poly(&points, false), 0, 0.).unwrap(), expected);
}

#[test]
fn closed_seam_is_not_snapped_across_the_plane() {
    // End-to-start gap is 2^-43, below both old cleanup thresholds.
    let d = 2_f64.powi(-44);
    let mut points = vec![[-d, 0., 0.], [-d, 1., 0.], [d, 0., 0.]];
    let expected = [[0., 0.5, 0.], [0., 0., 0.]];
    assert_eq!(hits(&poly(&points, true), 0, 0.).unwrap(), expected);
    points.push(points[0]);
    assert_eq!(hits(&poly(&points, true), 0, 0.).unwrap(), expected);
}

#[test]
fn near_misses_and_fully_coplanar_short_edges_are_empty() {
    let d = 2_f64.powi(-36);
    for sign in [-1., 1.] {
        let points = [[sign * d, 0., 0.], [sign * 2. * d, d, 0.]];
        assert!(hits(&poly(&points, false), 0, 0.).unwrap().is_empty());
    }
    let points = [[0., 0., 0.], [0., d, 0.]];
    assert!(hits(&poly(&points, false), 0, 0.).unwrap().is_empty());
}

#[test]
fn short_negative_side_endpoint_and_exact_repeats() {
    let d = 2_f64.powi(-36);
    let p = [0., d, 0.];
    let a = [-d, 0., 0.];
    assert_eq!(hits(&poly(&[a, p], false), 0, 0.).unwrap(), [p]);
    assert_eq!(hits(&poly(&[p, a], false), 0, 0.).unwrap(), [p]);
    let b = [d, 0., 0.];
    assert_eq!(
        hits(&poly(&[a, a, b, b], false), 0, 0.).unwrap(),
        [[0., 0., 0.]]
    );
}

#[test]
fn native_quadratic_short_samples_keep_the_analytic_crossing() {
    let d = 2_f64.powi(-36);
    // Polynomial Bézier: x(t) = d(2t-1), y(t) = 4dt².
    // Its unique X=0 crossing is (0,d,0), at t=1/2, a dense sample.
    let g = CurveGeometry::nurbs(
        NurbsCurve::bezier(vec![[-d, 0., 0.], [0., 0., 0.], [d, 4. * d, 0.]]).unwrap(),
    );
    let curve = Value::Curve(Arc::new(Curve {
        points: g.preview(16, &|| false).unwrap(),
        closed: g.closed().unwrap(),
        geometry: Some(g),
    }));
    let p = hits(&curve, 0, 0.).unwrap();
    assert_eq!(p.len(), 1);
    assert!(p[0][0].abs() <= d * 1e-12, "{p:?}");
    assert!((p[0][1] - d).abs() <= d * 1e-12, "{p:?}");
    assert_eq!(p[0][2], 0.);
}

#[test]
fn invalid_and_cancelled_inputs_still_error() {
    let d = 2_f64.powi(-36);
    let p = [0.; 3];
    assert!(hits(&poly(&[p, p], false), 0, 0.).is_err());
    assert!(hits(&poly(&[p, [f64::NAN, 0., 0.]], false), 0, 0.).is_err());
    let curve = poly(&[[-d, 0., 0.], [d, 0., 0.]], false);
    let zero = Value::Number(0.);
    assert!(run_item(K::CurvePlaneIntersect, &[&curve, &zero, &zero], &|| true).is_err());
}
