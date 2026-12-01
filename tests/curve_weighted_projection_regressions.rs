use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use std::cell::Cell;

fn weighted_line(weights: [f64; 2]) -> CurveGeometry {
    CurveGeometry::nurbs(
        NurbsCurve::new(
            1,
            vec![[0.; 3], [100., 0., 0.]],
            weights.to_vec(),
            vec![0., 0., 1., 1.],
        )
        .unwrap(),
    )
}

#[test]
fn rational_projection_resolves_a_near_endpoint_parameter() {
    let weight = 1e-12;
    let curve = weighted_line([weight, 1.]);
    for fraction in [0.25, 0.5, 0.75] {
        let p = [100. * fraction, 1., 0.];
        let expected = fraction * weight / (1. - fraction + fraction * weight);
        let t = curve.closest_parameter(p, &|| false).unwrap();
        assert!(
            (t - expected).abs() <= expected * 2e-15,
            "t={t} vs {expected}"
        );
        let q = curve.point(t).unwrap();
        assert!((q[0] - p[0]).abs() < 1e-9, "{q:?} vs {p:?}");
        assert_eq!([q[1], q[2]], [0., 0.]);
    }
}

#[test]
fn reversed_extreme_weights_choose_a_representable_nearby_point() {
    let curve = weighted_line([1e-12, 1.]).reversed();
    let t = curve.closest_parameter([25., 1., 0.], &|| false).unwrap();
    assert!(t < 1. && t > 0.999_999_999);
    let error = |t| (curve.point(t).unwrap()[0] - 25.).abs();
    assert!(error(t) < 0.01, "t={t}, error={}", error(t));
    assert!(error(t) <= error(t.next_down()) && error(t) <= error(t.next_up()));
}

#[test]
fn trimmed_projection_finds_the_nearest_segment_not_just_the_nearest_knot() {
    let curve = CurveGeometry::nurbs(
        NurbsCurve::new(
            1,
            vec![[0.; 3], [100., 0., 0.], [100., 50., 0.]],
            vec![1e-12, 1., 0.5],
            vec![0., 0., 0.5, 1., 1.],
        )
        .unwrap(),
    )
    .subcurve(0., 0.8)
    .unwrap();
    for (query, expected) in [
        ([25., 1., 0.], [25., 0., 0.]),
        ([98., 12., 0.], [100., 12., 0.]),
    ] {
        let t = curve.closest_parameter(query, &|| false).unwrap();
        let q = curve.point(t).unwrap();
        assert!(
            q.into_iter()
                .zip(expected)
                .all(|(p, e)| (p - e).abs() < 1e-9),
            "{q:?} vs {expected:?}"
        );
    }
}

#[test]
fn projection_handles_flat_spans_endpoints_invalid_values_and_cancellation() {
    let curve = weighted_line([1e-12, 1.]);
    for (x, t) in [(-1., 0.), (101., 1.)] {
        assert_eq!(curve.closest_parameter([x, 1., 0.], &|| false).unwrap(), t);
    }
    let flat = CurveGeometry::nurbs(
        NurbsCurve::polyline(vec![[0.; 3], [0.; 3], [100., 0., 0.]], false).unwrap(),
    );
    assert_eq!(
        flat.closest_parameter([-1., 0., 0.], &|| false).unwrap(),
        0.
    );
    for query in [[f64::NAN, 0., 0.], [0., f64::INFINITY, 0.], [f64::MAX; 3]] {
        assert!(curve.closest_parameter(query, &|| false).is_err());
    }
    let calls = Cell::new(0);
    let stop = || {
        calls.set(calls.get() + 1);
        calls.get() > 2
    };
    assert!(flat.closest_parameter([30., 0., 0.], &stop).is_err());
}
