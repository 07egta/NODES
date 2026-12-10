//! Analytic expectations for the existing sampled CurvePlaneIntersect point list.
//! No continuous NURBS root isolation or Grasshopper runtime parity is claimed.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::gh_curve_surface::run_item;
use nodes::model::{Curve, NodeKind as K, Value};
use std::sync::Arc;

type P = [f64; 3];

fn poly(path: &[P], closed: bool) -> Value {
    Value::Curve(Arc::new(Curve {
        points: path.to_vec(),
        closed,
        geometry: None,
    }))
}

fn quadratic(points: Vec<P>) -> Value {
    let geometry = CurveGeometry::nurbs(NurbsCurve::bezier(points).unwrap());
    Value::Curve(Arc::new(Curve {
        points: geometry.preview(32, &|| false).unwrap(),
        closed: geometry.closed().unwrap(),
        geometry: Some(geometry),
    }))
}

fn hits(c: &Value, axis: usize, position: f64) -> Vec<P> {
    let args = [c, &Value::Number(axis as f64), &Value::Number(position)];
    run_item(K::CurvePlaneIntersect, &args, &|| false)
        .unwrap()
        .into_iter()
        .map(|value| match value {
            Value::Point(p) => p,
            other => panic!("expected a point, got {other:?}"),
        })
        .collect()
}

fn p(x: f64, y: f64) -> P {
    [x, y, 0.]
}

#[test]
fn isolated_contacts_and_endpoints_are_independent_of_side_and_axis() {
    for axis in 0..3 {
        let other = (axis + 1) % 3;
        let at = |x, y| {
            let mut point = [0.; 3];
            point[axis] = x;
            point[other] = y;
            point
        };
        for sign in [-1., 1.] {
            let a = at(sign, 0.);
            let b = at(-0., 1.);
            let c = at(sign, 2.);
            assert_eq!(hits(&poly(&[a, b, c], false), axis, 0.), [b]);
            assert_eq!(hits(&poly(&[a, b], false), axis, 0.), [b]);
            assert_eq!(hits(&poly(&[b, a], false), axis, 0.), [b]);
            assert_eq!(hits(&poly(&[b, a, c, b], true), axis, 0.), [b]);
        }
    }
}

#[test]
fn overlap_reports_only_transitions_and_fully_coplanar_is_empty() {
    let a = p(-1., 0.);
    let b = p(0., 1.);
    let c = p(0., 2.);
    let d = p(1., 3.);
    assert_eq!(hits(&poly(&[a, b, c, d], false), 0, 0.), [b, c]);
    assert_eq!(hits(&poly(&[b, c, d], false), 0, 0.), [c]);
    assert_eq!(hits(&poly(&[a, b, c], false), 0, 0.), [b]);
    assert!(hits(&poly(&[b, c], false), 0, 0.).is_empty());
    assert!(hits(&poly(&[b, c, p(0., 3.)], true), 0, 0.).is_empty());
    assert_eq!(
        hits(&poly(&[b, c, d, a, b], true), 0, 0.),
        [b, c, p(0., 1.5)]
    );
}

#[test]
fn duplicates_are_by_visit_not_global_spatial_position() {
    let a = p(-1., 0.);
    let b = p(0., 1.);
    let c = p(-1., 2.);
    assert_eq!(hits(&poly(&[a, b, b, c, b], false), 0, 0.), [b, b]);
    assert_eq!(hits(&poly(&[b, b, a, c, b], true), 0, 0.), [b]);
    assert_eq!(hits(&poly(&[b, a, c, b], false), 0, 0.), [b, b]);
}

#[test]
fn tiny_distinct_vertices_and_close_crossings_survive_thinning() {
    let d = 2_f64.powi(-40);
    let path = [p(-d, 0.), p(d, d), p(-d, 2. * d)];
    assert_eq!(
        hits(&poly(&path, false), 0, 0.),
        [p(0., 0.5 * d), p(0., 1.5 * d)]
    );
    assert!(hits(&poly(&[p(d, 0.), p(2. * d, d)], false), 0, 0.).is_empty());
    let tiny = f64::from_bits(1);
    assert_eq!(
        hits(&poly(&[p(-tiny, 0.), p(tiny, 2.)], false), 0, 0.),
        [p(0., 1.)]
    );
    assert!(hits(&poly(&[p(tiny, 0.), p(tiny, 1.)], false), 0, 0.).is_empty());
}

#[test]
fn near_closed_seam_is_not_an_exact_duplicate() {
    let d = 2_f64.powi(-44);
    let path = [p(-d, 0.), p(-1., 1.), p(d, 0.)];
    let found = hits(&poly(&path, true), 0, 0.);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0][0], 0.);
    assert!(found[0][1] > 0.);
    assert_eq!(found[1], p(0., 0.));
}

#[test]
fn translated_crossing_is_on_plane_and_reversal_stable() {
    let plane = 2_f64.powi(29);
    let step = 2_f64.powi(-23);
    // The line reaches the plane at one quarter of its parameter span.
    let a = p(plane - step, 8.);
    let b = p(plane + 3. * step, 12.);
    for path in [[a, b], [b, a]] {
        assert_eq!(hits(&poly(&path, false), 0, plane), [p(plane, 9.)]);
    }
    assert!(hits(&poly(&[p(plane + step, 0.), b], false), 0, plane).is_empty());
}

#[test]
fn exact_quadratic_with_sampled_tangency_and_near_miss() {
    // x(t) = sign*(2t-1)^2 + offset, y(t) = 2t.
    // t=1/2 is an existing DENSE sample; the zero is double, not a crossing.
    for sign in [-1., 1.] {
        let curve = quadratic(vec![p(sign, 0.), p(-sign, 1.), p(sign, 2.)]);
        assert_eq!(hits(&curve, 0, 0.), [p(0., 1.)]);
        let d = sign * 2_f64.powi(-40);
        let miss = quadratic(vec![p(sign + d, 0.), p(-sign + d, 1.), p(sign + d, 2.)]);
        assert!(hits(&miss, 0, 0.).is_empty());
    }
    let plane = quadratic(vec![p(0., 0.), p(0., 1.), p(0., 2.)]);
    assert!(hits(&plane, 0, 0.).is_empty());
}

#[test]
fn malformed_or_cancelled_input_is_not_a_successful_empty_intersection() {
    let bad = poly(&[p(-1., 0.), p(f64::NAN, 0.), p(1., 0.)], false);
    let axis = Value::Number(0.);
    let position = Value::Number(0.);
    assert!(run_item(K::CurvePlaneIntersect, &[&bad, &axis, &position], &|| false).is_err());
    let good = poly(&[p(-1., 0.), p(1., 0.)], false);
    assert!(run_item(K::CurvePlaneIntersect, &[&good, &axis, &position], &|| true).is_err());
    let zero = poly(&[p(0., 0.), p(0., 0.)], false);
    assert!(
        run_item(K::CurvePlaneIntersect, &[&zero, &axis, &position], &|| {
            false
        })
        .is_err()
    );
}
