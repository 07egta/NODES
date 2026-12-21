//! Scalar-only analytic length for well-conditioned, unweighted quadratic Beziers.
//! The inverse arc-length table deliberately does not call this module.
use super::{CurveGeometry, cross, dot, norm, scale, sub, xyz};

pub(super) fn try_length(curve: &CurveGeometry) -> Option<f64> {
    let n = curve.as_nurbs()?;
    // A single polynomial Bezier on the unit clock has an affine velocity.
    // Do not classify approximately circular, rational, trimmed, periodic,
    // multi-span or short-clock curves: retain their existing safeguards.
    if n.periodic
        || n.degree != 2
        || n.h.len() != 3
        || n.knots != [0., 0., 0., 1., 1., 1.]
        || (curve.interval != [0., 1.] && curve.interval != [1., 0.])
        || n.h
            .iter()
            .any(|p| p[3] != 1. || p[..3].iter().any(|v| !v.is_finite() || v.abs() > 1e100))
    {
        return None;
    }

    // C'(t) = 2*((1-t)*a + t*b). Normalize before taking dot products
    // or evaluating the primitive to avoid overflow and underflow.
    let a = sub(xyz(n.h[1]), xyz(n.h[0]));
    let b = sub(xyz(n.h[2]), xyz(n.h[1]));
    let magnitude = a.iter().chain(&b).fold(0_f64, |m, v| m.max(v.abs()));
    if !(1e-100..=1e100).contains(&magnitude) {
        return None;
    }
    let an = a.map(|v| v / magnitude);
    let bn = b.map(|v| v / magnitude);
    let value = if a == b {
        // Constant velocity (an exactly linear quadratic).
        2. * magnitude * norm(an)
    } else {
        let dv = sub(bn, an);
        let delta = norm(dv);
        // Subtracting nearly equal primitive values is ill-conditioned.
        // The existing quadrature handles this and near-stationary cases.
        if delta < 1. / 64. {
            return None;
        }
        let axis = scale(dv, 1. / delta);
        let x = dot(an, axis);
        let y = x + delta;
        let h = norm(cross(an, axis));
        if h < 1e-6 {
            return None;
        }
        // Integral of sqrt(s*s+h*h) ds. The conservative conditioning
        // guards above keep both asinh and the primitive difference safe.
        let primitive = |s: f64| 0.5 * (s * s.hypot(h) + h * h * (s / h).asinh());
        2. * magnitude * ((primitive(y) - primitive(x)) / delta)
    };

    // Preserve the scalar/table geometric rejection witnesses. The
    // highly-weighted midpoint witness and optional certificate cannot
    // apply because all stored homogeneous weights are exactly one.
    if !value.is_finite()
        || value <= 0.
        || CurveGeometry::below_clamped_endpoint_chord(n, curve.interval, value)
        || curve.above_quadratic_polygon_bound(value)
    {
        None
    } else {
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::curve_geometry::NurbsCurve;

    fn parabola(k: f64) -> CurveGeometry {
        // C(t)=(t,k*t*t,0); exact integral of sqrt(1+4*k*k*t*t).
        CurveGeometry::nurbs(
            NurbsCurve::bezier(vec![[0., 0., 0.], [0.5, 0., 0.], [1., k, 0.]]).unwrap(),
        )
    }

    fn check(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() <= 1e-9 * (1. + expected.abs()),
            "{actual:.17} != {expected:.17}"
        );
    }

    #[test]
    fn polynomial_quadratic_matches_analytic_length_and_legacy_table() {
        for k in [1_f64, 10., 1000., 100_000.] {
            let z = 2. * k;
            let expected = 0.5 * (1_f64.hypot(z) + z.asinh() / z);
            for g in [parabola(k), parabola(k).reversed()] {
                let fast = try_length(&g).expect("analytic path should be selected");
                check(fast, expected);
                check(g.length_value(&|| false).unwrap(), expected);
                check(g.length_table(&|| false).unwrap().total(), expected);
                assert_eq!(g.length_value(&|| false).unwrap().to_bits(), fast.to_bits());
                assert_eq!(
                    g.length_value(&|| true).unwrap_err(),
                    "計算を停止しました。"
                );
            }
        }
    }

    #[test]
    fn exact_affine_quadratic_and_degree_one_line() {
        let a = [0., 0., 0.];
        let m = [1.5, 2., 0.];
        let b = [3., 4., 0.];
        let quadratic = CurveGeometry::nurbs(NurbsCurve::bezier(vec![a, m, b]).unwrap());
        let linear = CurveGeometry::nurbs(NurbsCurve::bezier(vec![a, b]).unwrap());
        for g in [quadratic.clone(), quadratic.reversed()] {
            assert_eq!(try_length(&g), Some(5.));
            check(g.length_value(&|| false).unwrap(), 5.);
            check(g.length_table(&|| false).unwrap().total(), 5.);
        }
        assert_eq!(try_length(&linear), None);
        check(linear.length_value(&|| false).unwrap(), 5.);
    }

    #[test]
    fn rational_arcs_high_curvature_and_other_exclusions_keep_legacy_path() {
        use std::f64::consts::FRAC_PI_2;
        for r in [1e-6, 1., 100.] {
            let g = CurveGeometry::arc([0.; 3], [r, 0., 0.], [0., r, 0.], 0., FRAC_PI_2).unwrap();
            for curve in [g.clone(), g.reversed()] {
                assert_eq!(try_length(&curve), None);
                check(curve.length_value(&|| false).unwrap(), r * FRAC_PI_2);
                // Excluded from the quadratic shortcut, the scalar value comes from
                // the next dispatcher in line: the analytic circular-arc fast path
                // (#1780), then the rational Gauss–Kronrod path when it accepts the
                // arc, otherwise the legacy table.
                let next = super::super::scalar_length_fast::try_length(&curve)
                    .or_else(|| {
                        super::super::scalar_rational_length::try_length(&curve, &|| false, &mut 0)
                            .unwrap()
                    })
                    .unwrap_or_else(|| curve.length_table(&|| false).unwrap().total());
                assert_eq!(
                    curve.length_value(&|| false).unwrap().to_bits(),
                    next.to_bits()
                );
            }
        }
        let multi = CurveGeometry::nurbs(
            NurbsCurve::uniform(
                vec![[0.; 3], [1., 2., 0.], [3., -1., 2.], [5., 0., 0.]],
                2,
                false,
            )
            .unwrap(),
        );
        let cusp =
            CurveGeometry::nurbs(NurbsCurve::bezier(vec![[0.; 3], [1., 0., 0.], [0.; 3]]).unwrap());
        let shifted_clock = CurveGeometry::nurbs(
            NurbsCurve::new(
                2,
                vec![[0.; 3], [0.5, 0., 0.], [1., 1., 0.]],
                vec![1.; 3],
                vec![1., 1., 1., 2., 2., 2.],
            )
            .unwrap(),
        );
        for g in [
            parabola(1e9),
            parabola(0.001),
            parabola(1.).subcurve(0.2, 0.8).unwrap(),
            multi,
            cusp,
            shifted_clock,
        ] {
            assert_eq!(try_length(&g), None);
            assert_eq!(
                g.length_value(&|| false),
                g.length_table(&|| false).map(|t| t.total())
            );
        }
    }

    #[test]
    fn large_and_small_scales_match_scaled_analytic_reference() {
        let expected = 0.5 * (1_f64.hypot(2.) + 2_f64.asinh() / 2.);
        for s in [1e-90, 1e90] {
            let g = CurveGeometry::nurbs(
                NurbsCurve::bezier(vec![[0.; 3], [0.5 * s, 0., 0.], [s, s, 0.]]).unwrap(),
            );
            let actual = try_length(&g).expect("normalized analytic path");
            assert!((actual / s - expected).abs() < 1e-12);
            assert_eq!(g.length_value(&|| false).unwrap(), actual);
        }
    }

    #[test]
    #[ignore = "manual release timing; no machine-dependent timing assertion"]
    fn benchmark_scalar_quadratic_vs_legacy_table() {
        use std::{hint::black_box, time::Instant};
        for k in [1., 10., 1000.] {
            let curve = parabola(k);
            const ITERATIONS: usize = 10_000;
            let start = Instant::now();
            for _ in 0..ITERATIONS {
                black_box(black_box(&curve).length_table(&|| false).unwrap().total());
            }
            let old = start.elapsed();
            let start = Instant::now();
            for _ in 0..ITERATIONS {
                black_box(black_box(&curve).length_value(&|| false).unwrap());
            }
            let new = start.elapsed();
            println!("k={k}: table={old:?}; scalar={new:?}; analytic derivative samples=0");
        }
    }
}
