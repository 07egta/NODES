//! Public arc-length inverse contract, independent of the quadrature/table internals.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2};

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} != {expected} (tol {tolerance})"
    );
}

fn near_point(actual: [f64; 3], expected: [f64; 3], tolerance: f64) {
    for (a, e) in actual.into_iter().zip(expected) {
        near(a, e, tolerance);
    }
}

#[test]
fn oblique_rational_line_inverse_uses_physical_distance() {
    for k in [1., 4.] {
        let base = CurveGeometry::nurbs(
            NurbsCurve::new(
                1,
                vec![[1., -2., 5.], [4., 2., 17.]],
                vec![1., k],
                vec![2., 2., 10., 10.],
            )
            .unwrap(),
        );
        // The line has length 13, and its rational clock is
        // x = k*u / (1-u+k*u), where x is the fraction of physical length.
        for reversed in [false, true] {
            let curve = if reversed {
                base.reversed()
            } else {
                base.clone()
            };
            let table = curve.length_table(&|| false).unwrap();
            near(table.total(), 13., 1e-12);
            assert_eq!(table.parameter(&curve, 0., &|| false).unwrap(), 0.);
            assert_eq!(
                table.parameter(&curve, table.total(), &|| false).unwrap(),
                1.
            );
            for f in [0.875, 0.125, 0.5, 0.25, 0.875] {
                let x = if reversed { 1. - f } else { f };
                let u = x / (k + (1. - k) * x);
                let expected = if reversed { 1. - u } else { u };
                let t = table.parameter(&curve, 13. * f, &|| false).unwrap();
                near(t, expected, 1e-12);
                near_point(
                    curve.point(t).unwrap(),
                    [1. + 3. * x, -2. + 4. * x, 5. + 12. * x],
                    1e-11,
                );
            }
        }
    }
}

// Two exact rational quadratic quarter-circles in the same plane.
// The nonuniform native clock has widths 1 and 7, and each span has
// a distinct Mobius reparameterization of the standard quarter-circle.
const RADIUS: f64 = 12.;

fn semicircle() -> CurveGeometry {
    let r = RADIUS;
    let w = FRAC_1_SQRT_2;
    CurveGeometry::nurbs(
        NurbsCurve::new(
            2,
            vec![
                [r, 0., 3.],
                [r, r, 3.],
                [0., r, 3.],
                [-r, r, 3.],
                [-r, 0., 3.],
            ],
            vec![1., 2. * w, 4., 2. * w, 1.],
            vec![2., 2., 2., 3., 3., 10., 10., 10.],
        )
        .unwrap(),
    )
}

fn angle_at_native(native: f64) -> f64 {
    let (u, k, offset) = if native <= 3. {
        (native - 2., 2., 0.)
    } else {
        ((native - 3.) / 7., 0.5, FRAC_PI_2)
    };
    let v = k * u / (1. - u + k * u);
    offset + 2. * (v / (std::f64::consts::SQRT_2 * (1. - v) + v)).atan()
}

fn native_at_angle(angle: f64) -> f64 {
    let (local_angle, k, start, width) = if angle <= FRAC_PI_2 {
        (angle, 2., 2., 1.)
    } else {
        (angle - FRAC_PI_2, 0.5, 3., 7.)
    };
    // Invert tan(theta/2) and then the Mobius clock analytically.
    let q = (local_angle / 2.).tan();
    let v = q / (FRAC_1_SQRT_2 + (1. - FRAC_1_SQRT_2) * q);
    let u = v / (k + (1. - k) * v);
    start + width * u
}

#[test]
fn nonuniform_rational_arc_inverse_matches_angle_and_native_clock() {
    let base = semicircle();
    // Single-span, multi-span, and trimmed active intervals in both directions.
    for [start, end] in [
        [2., 3.],
        [3., 2.],
        [2., 10.],
        [10., 2.],
        [2.5, 6.5],
        [6.5, 2.5],
    ] {
        let curve = base
            .subcurve((start - 2.) / 8., (end - 2.) / 8.)
            .unwrap();
        let table = curve.length_table(&|| false).unwrap();
        let a = angle_at_native(start);
        let b = angle_at_native(end);
        let exact_length = RADIUS * (b - a).abs();
        near(table.total(), exact_length, 2e-7);
        assert_eq!(table.parameter(&curve, 0., &|| false).unwrap(), 0.);
        assert_eq!(
            table.parameter(&curve, table.total(), &|| false).unwrap(),
            1.
        );
        let mut previous = 0.;
        for f in [
            0.001, 0.02, 0.125, 0.25, 0.49, 0.5, 0.51, 0.75, 0.9, 0.999,
        ] {
            // Distances come from the independent formula, not table.total().
            let s = exact_length * f;
            let t = table.parameter(&curve, s, &|| false).unwrap();
            assert!(t >= previous && t <= 1.);
            previous = t;
            let angle = a + (b - a) * f;
            let expected = (native_at_angle(angle) - start) / (end - start);
            near(t, expected, 2e-8);
            let actual_angle = angle_at_native(start + (end - start) * t);
            near(RADIUS * (actual_angle - a).abs(), s, 2e-7);
            near_point(
                curve.point(t).unwrap(),
                [RADIUS * angle.cos(), RADIUS * angle.sin(), 3.],
                2e-7,
            );
        }
        if start.min(end) < 3. && start.max(end) > 3. {
            // Physical length to the join is independent of the arc table.
            let s = RADIUS * (FRAC_PI_2 - a).abs();
            let t = table.parameter(&curve, s, &|| false).unwrap();
            near(t, (3. - start) / (end - start), 2e-8);
            near_point(curve.point(t).unwrap(), [0., RADIUS, 3.], 2e-7);
        }
    }
}

#[test]
fn stationary_endpoint_inverse_has_analytic_parameter_not_just_point() {
    // C(t) = (9*t^2, 0, 0), so the speed is zero at the start.
    let base = CurveGeometry::nurbs(
        NurbsCurve::bezier(vec![[0.; 3], [0.; 3], [9., 0., 0.]]).unwrap(),
    );
    for reversed in [false, true] {
        let curve = if reversed {
            base.reversed()
        } else {
            base.clone()
        };
        let table = curve.length_table(&|| false).unwrap();
        near(table.total(), 9., 1e-12);
        for f in [
            2_f64.powi(-36),
            2_f64.powi(-24),
            0.01,
            0.25,
            0.81,
            1. - 2_f64.powi(-24),
        ] {
            let expected = if reversed {
                1. - (1. - f).sqrt()
            } else {
                f.sqrt()
            };
            let t = table.parameter(&curve, 9. * f, &|| false).unwrap();
            near(t, expected, 2e-8);
            let distance = if reversed {
                9. * (1. - (1. - t).powi(2))
            } else {
                9. * t * t
            };
            near(distance, 9. * f, 1e-10);
        }
        for invalid in [-1., table.total().next_up(), f64::NAN, f64::INFINITY] {
            assert!(table.parameter(&curve, invalid, &|| false).is_err());
        }
        assert!(table.parameter(&curve, 4., &|| true).is_err());
    }
}
