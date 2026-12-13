//! Independent analytical roots, residuals and binary64 boundary cases.
use nodes::polynomial_roots::{RealRoot, RealRoots, RootError, solve_real_roots};

fn finite(coefficients: [f64; 4]) -> Vec<RealRoot> {
    match solve_real_roots(coefficients).unwrap() {
        RealRoots::Finite(roots) => roots,
        RealRoots::AllReal => panic!("expected finite solution set"),
    }
}

// Independent normalized Horner residual. Use the reversed polynomial
// for |x| > 1 to avoid overflowing x^2 or x^3.
fn residual(coefficients: [f64; 4], x: f64) -> f64 {
    let scale = coefficients.iter().map(|v| v.abs()).fold(0.0, f64::max);
    let mut terms = coefficients.map(|v| v / scale);
    let t = if x.abs() > 1.0 {
        terms.reverse();
        1.0 / x
    } else {
        x
    };
    let (mut numerator, mut denominator) = (0.0_f64, 0.0_f64);
    for coefficient in terms {
        numerator = numerator.mul_add(t, coefficient);
        denominator = denominator.mul_add(t.abs(), coefficient.abs());
    }
    if denominator == 0.0 {
        assert_eq!(numerator, 0.0);
        0.0
    } else {
        numerator.abs() / denominator
    }
}

fn check(coefficients: [f64; 4], expected: &[(f64, u8)]) {
    let roots = finite(coefficients);
    assert_eq!(roots.len(), expected.len(), "{coefficients:?}");
    for (actual, &(value, multiplicity)) in roots.iter().zip(expected) {
        assert_eq!(actual.multiplicity, multiplicity, "{coefficients:?}");
        if value == 0.0 {
            assert_eq!(actual.value.to_bits(), 0);
        } else {
            assert!(
                (actual.value - value).abs() / value.abs() <= 16.0 * f64::EPSILON,
                "{coefficients:?}: {actual:?} != {value}"
            );
        }
        assert!(residual(coefficients, actual.value) <= 32.0 * f64::EPSILON);
    }
    assert!(roots.windows(2).all(|pair| pair[0].value < pair[1].value));
}

#[test]
fn exact_degree_reduction_and_constants() {
    assert_eq!(solve_real_roots([0.0; 4]), Ok(RealRoots::AllReal));
    assert_eq!(solve_real_roots([-0.0; 4]), Ok(RealRoots::AllReal));
    check([0.0, 0.0, 0.0, 3.0], &[]);
    check([0.0, 0.0, 2.0, -6.0], &[(3.0, 1)]);
    check([0.0, 0.0, -3.0, 0.0], &[(0.0, 1)]);
    check([0.0, 0.0, 3.0, -1.0], &[(1.0 / 3.0, 1)]);
}

#[test]
fn quadratics_cancellation_and_discriminant() {
    check([0.0, 1.0, -3.0, 2.0], &[(1.0, 1), (2.0, 1)]);
    check([0.0, -1.0, 3.0, -2.0], &[(1.0, 1), (2.0, 1)]);
    check([0.0, 1.0, 2.0, 1.0], &[(-1.0, 2)]);
    check([0.0, 9.0, -6.0, 1.0], &[(1.0 / 3.0, 2)]);
    check([0.0, 1.0, 0.0, 1.0], &[]);
    check([0.0, 1.0, -1e16, 1.0], &[(1e-16, 1), (1e16, 1)]);
    check([0.0, 1.0, 0.0, -4.0], &[(-2.0, 1), (2.0, 1)]);
}

#[test]
fn cubic_analytic_and_multiple_roots() {
    check([1.0, -6.0, 11.0, -6.0], &[(1.0, 1), (2.0, 1), (3.0, 1)]);
    check([-1.0, 6.0, -11.0, 6.0], &[(1.0, 1), (2.0, 1), (3.0, 1)]);
    check([1.0, 0.0, -3.0, 2.0], &[(-2.0, 1), (1.0, 2)]);
    check([1.0, 0.0, -3.0, -2.0], &[(-1.0, 2), (2.0, 1)]);
    check([9.0, 12.0, -11.0, 2.0], &[(-2.0, 1), (1.0 / 3.0, 2)]);
    check([27.0, -27.0, 9.0, -1.0], &[(1.0 / 3.0, 3)]);
    check([1.0, 0.0, 0.0, 0.0], &[(0.0, 3)]);
    check([1.0, 0.0, 0.0, 1.0], &[(-1.0, 1)]);
    check([1.0, 0.0, -1.0, 0.0], &[(-1.0, 1), (0.0, 1), (1.0, 1)]);
    check([1.0, -1.0, 0.0, 0.0], &[(0.0, 2), (1.0, 1)]);
}

#[test]
fn coefficient_scale_and_degree_are_not_tolerance_based() {
    let tiny = f64::from_bits(1);
    check([0.0, tiny, -tiny, 0.0], &[(0.0, 1), (1.0, 1)]);
    check([0.0, 1.0, -tiny, 0.0], &[(0.0, 1), (tiny, 1)]);
    check([0.0, 1.0, tiny, -1.0], &[(-1.0, 1), (1.0, 1)]);
    check([1.0, 7.0, tiny, -36.0], &[(-6.0, 1), (-3.0, 1), (2.0, 1)]);
    check([0.0, f64::MAX, -f64::MAX, 0.0], &[(0.0, 1), (1.0, 1)]);
    for scale in [2.0_f64.powi(-900), 2.0_f64.powi(900)] {
        check(
            [scale, -6.0 * scale, 11.0 * scale, -6.0 * scale],
            &[(1.0, 1), (2.0, 1), (3.0, 1)],
        );
    }
    check([1e-300, 1.0, -3.0, 2.0], &[(-1e300, 1), (1.0, 1), (2.0, 1)]);
    check(
        [1.0, 0.0, 0.0, -2.0_f64.powi(-900)],
        &[(2.0_f64.powi(-300), 1)],
    );
}

#[test]
fn discriminant_sign_on_both_sides_of_repeated_root() {
    let below = 1.0_f64.next_down();
    let delta = (1.0 - below).sqrt();
    check(
        [0.0, 1.0, -2.0, below],
        &[(1.0 - delta, 1), (1.0 + delta, 1)],
    );
    check([0.0, 1.0, -2.0, 1.0_f64.next_up()], &[]);
    let three = [1.0, 0.0, -3.0, 2.0_f64.next_down()];
    let roots = finite(three);
    assert_eq!(roots.len(), 3);
    assert!(roots.iter().all(|r| r.multiplicity == 1));
    assert!(roots[0].value < -1.9 && roots[1].value < 1.0 && roots[2].value > 1.0);
    for r in roots {
        assert!(residual(three, r.value) <= 32.0 * f64::EPSILON);
    }
    let one = [1.0, 0.0, -3.0, 2.0_f64.next_up()];
    let roots = finite(one);
    assert_eq!(roots.len(), 1);
    assert!(roots[0].value < -1.9);
    assert!(residual(one, roots[0].value) <= 32.0 * f64::EPSILON);
}

#[test]
fn nonfinite_and_nonrepresentable_are_not_no_root_results() {
    for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for index in 0..4 {
            let mut coefficients = [1.0; 4];
            coefficients[index] = invalid;
            assert_eq!(
                solve_real_roots(coefficients),
                Err(RootError::NonFiniteCoefficient)
            );
        }
    }
    assert_eq!(
        solve_real_roots([0.0, 0.0, f64::MIN_POSITIVE, -f64::MAX]),
        Err(RootError::UnrepresentableRoot)
    );
    assert_eq!(
        solve_real_roots([0.0, 0.0, f64::MAX, f64::from_bits(1)]),
        Err(RootError::UnrepresentableRoot)
    );
}

#[test]
fn factored_integer_cubics_independent_oracle() {
    // Coefficients and expected roots come from explicit factorization,
    // not the production discriminant or bisection routines.
    for x in -4_i32..=4 {
        for y in x..=4 {
            for z in y..=4 {
                let coefficients = [
                    1.0,
                    f64::from(-(x + y + z)),
                    f64::from(x * y + x * z + y * z),
                    f64::from(-x * y * z),
                ];
                let mut expected: Vec<(f64, u8)> = Vec::new();
                for value in [x, y, z].map(f64::from) {
                    if let Some(last) = expected.last_mut().filter(|last| last.0 == value) {
                        last.1 += 1;
                    } else {
                        expected.push((value, 1));
                    }
                }
                check(coefficients, &expected);
            }
        }
    }
}
