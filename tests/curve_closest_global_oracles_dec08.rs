//! Independent analytic oracles for the existing Curve Closest Point/Parameter
//! entry points. No dependency on the staged grouped-output implementation.
//! Distance is derived from the returned point; main has no separate distance
//! port on these nodes. The ignored cases express desired behavior, not passes.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::curve_nodes::run_item;
use nodes::model::{Curve, NodeKind as K, Value};
use std::sync::Arc;

fn exact(g: &CurveGeometry) -> Value {
    Value::Curve(Arc::new(Curve {
        closed: g.closed().unwrap(),
        points: g.preview(32, &|| false).unwrap(),
        geometry: Some(g.clone()),
    }))
}

fn projection(g: &CurveGeometry, q: [f64; 3]) -> ([f64; 3], f64) {
    let curve = exact(g);
    let query = Value::Point(q);
    let p = run_item(K::CurveClosestPoint, &[&curve, &query], &|| false).unwrap();
    let t = run_item(K::CurveClosestParameter, &[&curve, &query], &|| false).unwrap();
    let [Value::Point(point)] = p.as_slice() else {
        panic!("expected exactly one point");
    };
    assert_eq!(t.len(), 1);
    let t = t[0].number().unwrap();
    assert!((0.0..=1.0).contains(&t), "parameter={t}");
    near_point(*point, g.point(t).unwrap(), 1e-10);
    (*point, t)
}

fn near(actual: f64, expected: f64, tol: f64) {
    assert!(
        actual.is_finite() && (actual - expected).abs() <= tol,
        "actual={actual}, expected={expected}, tol={tol}"
    );
}

fn near_point(actual: [f64; 3], expected: [f64; 3], tol: f64) {
    for (a, e) in actual.into_iter().zip(expected) {
        near(a, e, tol);
    }
}

fn distance(p: [f64; 3], q: [f64; 3]) -> f64 {
    (p[0] - q[0]).hypot(p[1] - q[1]).hypot(p[2] - q[2])
}

fn check(
    g: &CurveGeometry,
    q: [f64; 3],
    expected: [f64; 3],
    parameter: f64,
    d: f64,
    tol: f64,
) {
    let (p, t) = projection(g, q);
    near_point(p, expected, tol);
    near(t, parameter, tol);
    near(distance(p, q), d, tol);
}

fn parabola() -> CurveGeometry {
    // x = 2t - 1, y = x^2. Native domain [2, 10]; normalized t in [0, 1].
    CurveGeometry::nurbs(
        NurbsCurve::new(
            2,
            vec![[-1., 1., 0.], [0., -1., 0.], [1., 1., 0.]],
            vec![1.; 3],
            vec![2., 2., 2., 10., 10., 10.],
        )
        .unwrap(),
    )
}

fn circle() -> CurveGeometry {
    CurveGeometry::circle([0.; 3], [0., 0., 1.], 2.).unwrap()
}

fn u_shape() -> CurveGeometry {
    CurveGeometry::nurbs(
        NurbsCurve::polyline(
            vec![[-2., -1., 0.], [-2., 1., 0.], [2., 1., 0.], [2., -1., 0.]],
            false,
        )
        .unwrap(),
    )
}

#[test]
fn smooth_unequal_local_minima_choose_the_global_one() {
    // D^2(x)=(x-3/32)^2+(x^2-1)^2+9.
    // Its derivative is 2(2x^3-x-3/32). The only positive root is 3/4.
    // Reflection decreases D^2 for negative x, so the positive minimum wins.
    // The other stationary minimum is at negative x, not the answer.
    let g = parabola();
    let q = [3. / 32., 1., 3.];
    let expected = [0.75, 0.5625, 0.];
    let d = (9. + 637. / 1024_f64).sqrt();
    for (curve, t) in [(g.clone(), 0.875), (g.reversed(), 0.125)] {
        check(&curve, q, expected, t, d, 2e-6);
    }
}

#[test]
fn smooth_equal_minima_allow_either_consistent_candidate() {
    // D^2(x)=x^4-x^2+1 has equal minima at x=+/-sqrt(1/2).
    // Do not invent a GH tie winner, even for the reversed curve.
    let g = parabola();
    let q = [0., 1., 0.];
    let x = 0.5_f64.sqrt();
    let d = 0.75_f64.sqrt();
    for (curve, reversed) in [(g.clone(), false), (g.reversed(), true)] {
        let (p, t) = projection(&curve, q);
        let mut matched = false;
        for candidate in [-x, x] {
            let forward_t = (1. + candidate) / 2.;
            let expected_t = if reversed { 1. - forward_t } else { forward_t };
            matched |= (p[0] - candidate).abs() <= 2e-6
                && (t - expected_t).abs() <= 2e-6;
        }
        assert!(matched, "p={p:?}, t={t}");
        near(p[1], 0.5, 2e-6);
        near(p[2], 0., 2e-6);
        near(distance(p, q), d, 2e-6);
    }
}

#[test]
fn constrained_minimum_at_open_and_trimmed_endpoints() {
    let g = parabola();
    let q = [2., 1., 0.];
    // On the whole parabola, x<=1 and y<=1: (1,1) is the nearest.
    check(&g, q, [1., 1., 0.], 1., 1., 1e-8);
    check(&g.reversed(), q, [1., 1., 0.], 0., 1., 1e-8);
    // On x in [-1/2,1/2], the same bound gives the new right endpoint.
    let trimmed = g.subcurve(0.25, 0.75).unwrap();
    let d = 45_f64.sqrt() / 4.;
    check(&trimmed, q, [0.5, 0.25, 0.], 1., d, 1e-8);
    check(&trimmed.reversed(), q, [0.5, 0.25, 0.], 0., d, 1e-8);
}

#[test]
fn closed_circle_seam_and_axis_ties() {
    let g = circle();
    for curve in [g.clone(), g.reversed()] {
        let q = [3., 0., 4.];
        let (p, t) = projection(&curve, q);
        near_point(p, [2., 0., 0.], 2e-6);
        assert!(t <= 2e-6 || 1. - t <= 2e-6, "seam t={t}");
        near(distance(p, q), 17_f64.sqrt(), 2e-6);

        // All points of a circle are equidistant from a point on its axis.
        let q = [0., 0., 5.];
        let (p, _) = projection(&curve, q);
        near(p[0].hypot(p[1]), 2., 2e-6);
        near(p[2], 0., 2e-6);
        near(distance(p, q), 29_f64.sqrt(), 2e-6);
    }
}

#[test]
fn far_circle_query_has_analytic_rational_parameter() {
    let g = circle();
    // Radial direction (3/5,4/5). For the first rational quarter-arc,
    // tan(theta/2)=w*u/(1-u+w*u)=1/2, w=sqrt(1/2).
    // The full circle has four equal knot spans, so t=u/4.
    let t = 0.25 / (1. + 0.5_f64.sqrt());
    for (curve, t) in [(g.clone(), t), (g.reversed(), 1. - t)] {
        check(&curve, [300., 400., 0.], [1.2, 1.6, 0.], t, 498., 2e-5);
    }
}

#[test]
fn later_polyline_span_wins_despite_earlier_local_candidates() {
    let g = u_shape();
    let q = [2., 0., 8.];
    // Equal knot spans, not equal arc lengths. Right vertical midpoint
    // is t=5/6; the first vertical and connecting segment are farther.
    check(&g, q, [2., 0., 0.], 5. / 6., 8., 1e-8);
    check(&g.reversed(), q, [2., 0., 0.], 1. / 6., 8., 1e-8);
}

#[test]
#[ignore = "known distance-ordering gap: uniform circle samples round to a tie"]
fn very_far_circle_query_must_not_return_the_wrong_location() {
    let g = circle();
    let far = 2_f64.powi(60);
    // The true minimizer is (0,2), not the seam (2,0).
    // Both distances round to far; the point and parameter must decide.
    check(&g, [0., far, 0.], [0., 2., 0.], 0.25, far, 2e-6);
}

#[test]
#[ignore = "known distance-ordering gap: distinct linear-span distances round to a tie"]
fn very_far_polyline_query_must_compare_spans_without_rounded_ties() {
    let g = u_shape();
    let far = 2_f64.powi(60);
    check(&g, [2., 0., far], [2., 0., 0.], 5. / 6., far, 1e-8);
}

#[test]
#[ignore = "known global-search gap: an interior knot span has no uniform samples"]
fn narrow_interior_quadratic_span_can_hide_the_global_minimum() {
    // Three quadratic Bezier spans; the middle is a narrow excursion.
    // Its endpoints are (0,2), its middle control is (2,-2), so its
    // midpoint is exactly (1,0). The other spans lie on x=0.
    let a = 129. / 256.;
    let b = a + 2_f64.powi(-30);
    let t = (a + b) / 2.;
    let g = CurveGeometry::nurbs(
        NurbsCurve::new(
            2,
            vec![
                [0., 0., 0.],
                [0., 1., 0.],
                [0., 2., 0.],
                [2., -2., 0.],
                [0., 2., 0.],
                [0., 1., 0.],
                [0., 0., 0.],
            ],
            vec![1.; 7],
            vec![0., 0., 0., a, a, b, b, 1., 1., 1.],
        )
        .unwrap(),
    );
    near_point(g.point(t).unwrap(), [1., 0., 0.], 1e-9);
    let (p, actual_t) = projection(&g, [1., 0., 0.]);
    near_point(p, [1., 0., 0.], 1e-6);
    near(distance(p, [1., 0., 0.]), 0., 1e-6);
    near(actual_t, t, (b - a) * 1e-4);
}

#[test]
#[ignore = "known higher-degree gap: non-finite distances can yield a silent endpoint"]
fn unrepresentable_distance_must_not_publish_a_spurious_success() {
    let g = circle();
    let curve = exact(&g);
    let query = Value::Point([f64::MAX, f64::MAX, 0.]);
    for kind in [K::CurveClosestPoint, K::CurveClosestParameter] {
        assert!(run_item(kind, &[&curve, &query], &|| false).is_err());
    }
}
