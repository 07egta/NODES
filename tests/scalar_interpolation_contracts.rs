//! Scalar interpolation contracts: independent analytic expectations, not a Rhino runtime oracle.
use nodes::{
    math_nodes,
    model::{NodeKind, Value},
};

fn eval(kind: NodeKind, input: &[f64]) -> Result<f64, String> {
    let values: Vec<Value> = input.iter().copied().map(Value::Number).collect();
    let args: Vec<&Value> = values.iter().collect();
    let output = math_nodes::run_item(kind, &args, &|| false)?;
    assert_eq!(output.len(), 1, "{kind:?} must return one scalar");
    output[0].number()
}

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(actual.is_finite(), "non-finite result: {actual}");
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual:.17e} != {expected:.17e} (tol {tolerance:.3e})"
    );
}

#[test]
fn linear_interpolation_preserves_endpoints_and_extrapolates() {
    let a = -0.0;
    let b = f64::from_bits(1);
    assert_eq!(
        eval(NodeKind::Lerp, &[a, b, 0.0]).unwrap().to_bits(),
        a.to_bits()
    );
    assert_eq!(
        eval(NodeKind::Lerp, &[a, b, 1.0]).unwrap().to_bits(),
        b.to_bits()
    );

    close(eval(NodeKind::Lerp, &[2.0, 6.0, -0.5]).unwrap(), 0.0, 0.0);
    close(eval(NodeKind::Lerp, &[2.0, 6.0, 1.5]).unwrap(), 8.0, 0.0);
    close(eval(NodeKind::Lerp, &[6.0, 2.0, -0.5]).unwrap(), 8.0, 0.0);
    close(eval(NodeKind::Lerp, &[6.0, 2.0, 1.5]).unwrap(), 0.0, 0.0);
    close(eval(NodeKind::Lerp, &[4.0, 4.0, -100.0]).unwrap(), 4.0, 0.0);
    close(
        eval(NodeKind::Lerp, &[-f64::MAX, f64::MAX, 0.5]).unwrap(),
        0.0,
        0.0,
    );

    let mut previous = eval(NodeKind::Lerp, &[-3.5, 9.25, 0.0]).unwrap();
    for step in 1..=1000 {
        let t = step as f64 / 1000.0;
        let current = eval(NodeKind::Lerp, &[-3.5, 9.25, t]).unwrap();
        assert!(
            current >= previous,
            "linear interpolation regressed at t={t}"
        );
        previous = current;
    }

    // A legacy three-input node has no easing-mode input and remains linear.
    close(eval(NodeKind::Lerp, &[2.0, 6.0, 0.25]).unwrap(), 3.0, 0.0);
}

#[test]
fn linear_interpolation_rejects_non_finite_inputs_and_invalid_modes() {
    assert!(eval(NodeKind::Lerp, &[0.0, 1.0, f64::INFINITY]).is_err());
    assert!(eval(NodeKind::Lerp, &[0.0, 1.0, f64::NAN]).is_err());
    assert!(eval(NodeKind::Lerp, &[0.0, 1.0, 0.5, 4.0]).is_err());
    assert!(eval(NodeKind::Lerp, &[0.0, 1.0, 0.5, 1.5]).is_err());
}

#[test]
fn easing_modes_are_monotone_bounded_and_have_the_declared_endpoint_slopes() {
    // Mode 0 is linear; 1/2/3 are Ease In, Ease Out and Ease In-Out.
    close(
        eval(NodeKind::Lerp, &[0.0, 1.0, 0.25, 0.0]).unwrap(),
        0.25,
        0.0,
    );
    close(
        eval(NodeKind::Lerp, &[0.0, 1.0, 0.25, 1.0]).unwrap(),
        0.0625,
        0.0,
    );
    close(
        eval(NodeKind::Lerp, &[0.0, 1.0, 0.25, 2.0]).unwrap(),
        0.4375,
        0.0,
    );
    close(
        eval(NodeKind::Lerp, &[0.0, 1.0, 0.25, 3.0]).unwrap(),
        0.15625,
        0.0,
    );

    let eps = 1.0e-6;
    for mode in [1.0, 2.0, 3.0] {
        close(
            eval(NodeKind::Lerp, &[0.0, 1.0, -1.0, mode]).unwrap(),
            0.0,
            0.0,
        );
        close(
            eval(NodeKind::Lerp, &[0.0, 1.0, 2.0, mode]).unwrap(),
            1.0,
            0.0,
        );

        let mut previous = eval(NodeKind::Lerp, &[0.0, 1.0, 0.0, mode]).unwrap();
        for step in 1..=1000 {
            let t = step as f64 / 1000.0;
            let current = eval(NodeKind::Lerp, &[0.0, 1.0, t, mode]).unwrap();
            assert!(current >= previous, "easing mode {mode} regressed at t={t}");
            previous = current;
        }
    }
    assert!(eval(NodeKind::Lerp, &[0.0, 1.0, eps, 1.0]).unwrap() / eps < 1.0e-3);
    assert!((1.0 - eval(NodeKind::Lerp, &[0.0, 1.0, 1.0 - eps, 2.0]).unwrap()) / eps < 1.0e-3);
    assert!(eval(NodeKind::Lerp, &[0.0, 1.0, eps, 3.0]).unwrap() / eps < 1.0e-3);
    assert!((1.0 - eval(NodeKind::Lerp, &[0.0, 1.0, 1.0 - eps, 3.0]).unwrap()) / eps < 1.0e-3);

    // Ease In-Out is continuous through its midpoint.
    let left = eval(NodeKind::Lerp, &[0.0, 1.0, 0.5 - eps, 3.0]).unwrap();
    let middle = eval(NodeKind::Lerp, &[0.0, 1.0, 0.5, 3.0]).unwrap();
    let right = eval(NodeKind::Lerp, &[0.0, 1.0, 0.5 + eps, 3.0]).unwrap();
    assert!(left <= middle && middle <= right);
    close(middle, 0.5, 0.0);
}

#[test]
fn smoothstep_degrees_match_the_analytic_s3_s5_s7_polynomials() {
    let expected_at_quarter = [(3.0, 0.15625), (5.0, 0.103515625), (7.0, 0.070556640625)];
    for (degree, expected) in expected_at_quarter {
        close(
            eval(NodeKind::SmoothStep, &[0.25, 0.0, 1.0, 0.0, 1.0, degree]).unwrap(),
            expected,
            2.0e-16,
        );
        close(
            eval(NodeKind::SmoothStep, &[0.5, 0.0, 1.0, 0.0, 1.0, degree]).unwrap(),
            0.5,
            0.0,
        );
        close(
            eval(NodeKind::SmoothStep, &[0.75, 0.0, 1.0, 0.0, 1.0, degree]).unwrap(),
            1.0 - expected,
            2.0e-16,
        );
    }

    // The pre-existing one-input SmoothStep call still means S3 on [0, 1].
    close(
        eval(NodeKind::SmoothStep, &[0.25]).unwrap(),
        0.15625,
        2.0e-16,
    );
}

#[test]
fn smoothstep_is_monotone_continuous_clamped_and_supports_directed_ranges() {
    let eps = 1.0e-6;
    for degree in [3.0, 5.0, 7.0] {
        close(
            eval(NodeKind::SmoothStep, &[-eps, 0.0, 1.0, 0.0, 1.0, degree]).unwrap(),
            0.0,
            0.0,
        );
        close(
            eval(NodeKind::SmoothStep, &[0.0, 0.0, 1.0, 0.0, 1.0, degree]).unwrap(),
            0.0,
            0.0,
        );
        close(
            eval(NodeKind::SmoothStep, &[1.0, 0.0, 1.0, 0.0, 1.0, degree]).unwrap(),
            1.0,
            0.0,
        );
        close(
            eval(
                NodeKind::SmoothStep,
                &[1.0 + eps, 0.0, 1.0, 0.0, 1.0, degree],
            )
            .unwrap(),
            1.0,
            0.0,
        );

        let mut previous = 0.0;
        for step in 1..=1000 {
            let x = step as f64 / 1000.0;
            let current = eval(NodeKind::SmoothStep, &[x, 0.0, 1.0, 0.0, 1.0, degree]).unwrap();
            assert!(current >= previous, "S{degree} regressed at x={x}");
            close(
                current
                    + eval(NodeKind::SmoothStep, &[1.0 - x, 0.0, 1.0, 0.0, 1.0, degree]).unwrap(),
                1.0,
                3.0e-15,
            );
            previous = current;
        }

        // Constant extension joins the polynomial with zero slope at each edge.
        assert!(
            eval(NodeKind::SmoothStep, &[eps, 0.0, 1.0, 0.0, 1.0, degree]).unwrap() / eps < 1.0e-3
        );
        assert!(
            (1.0 - eval(
                NodeKind::SmoothStep,
                &[1.0 - eps, 0.0, 1.0, 0.0, 1.0, degree]
            )
            .unwrap())
                / eps
                < 1.0e-3
        );
    }

    close(
        eval(NodeKind::SmoothStep, &[15.0, 10.0, 20.0, -4.0, 8.0, 3.0]).unwrap(),
        2.0,
        0.0,
    );
    close(
        eval(NodeKind::SmoothStep, &[15.0, 20.0, 10.0, -4.0, 8.0, 3.0]).unwrap(),
        2.0,
        0.0,
    );
    close(
        eval(NodeKind::SmoothStep, &[20.0, 20.0, 10.0, -4.0, 8.0, 3.0]).unwrap(),
        -4.0,
        0.0,
    );
    close(
        eval(NodeKind::SmoothStep, &[10.0, 20.0, 10.0, -4.0, 8.0, 3.0]).unwrap(),
        8.0,
        0.0,
    );
    close(
        eval(NodeKind::SmoothStep, &[15.0, 10.0, 20.0, 8.0, -4.0, 3.0]).unwrap(),
        2.0,
        0.0,
    );

    // Scaling the directed domain avoids overflow for opposite finite extrema.
    close(
        eval(
            NodeKind::SmoothStep,
            &[0.0, -f64::MAX, f64::MAX, 0.0, 1.0, 3.0],
        )
        .unwrap(),
        0.5,
        0.0,
    );
}

#[test]
fn smoothstep_rejects_degenerate_domains_non_finite_values_and_invalid_degrees() {
    assert!(eval(NodeKind::SmoothStep, &[0.5, 1.0, 1.0, 0.0, 1.0, 3.0]).is_err());
    assert!(eval(NodeKind::SmoothStep, &[0.5, 0.0, 1.0, 0.0, 1.0, 4.0]).is_err());
    assert!(eval(NodeKind::SmoothStep, &[f64::NAN, 0.0, 1.0, 0.0, 1.0, 3.0]).is_err());
    assert!(
        eval(
            NodeKind::SmoothStep,
            &[0.5, 0.0, 1.0, f64::INFINITY, 1.0, 3.0]
        )
        .is_err()
    );
}

#[test]
fn bezier_value_clamps_parameter_and_is_monotone_for_ordered_controls() {
    close(
        eval(NodeKind::BezierValue, &[0.0, 1.0, 2.0, 3.0, -2.0]).unwrap(),
        0.0,
        0.0,
    );
    close(
        eval(NodeKind::BezierValue, &[0.0, 1.0, 2.0, 3.0, 0.0]).unwrap(),
        0.0,
        0.0,
    );
    close(
        eval(NodeKind::BezierValue, &[0.0, 1.0, 2.0, 3.0, 1.0]).unwrap(),
        3.0,
        0.0,
    );
    close(
        eval(NodeKind::BezierValue, &[0.0, 1.0, 2.0, 3.0, 2.0]).unwrap(),
        3.0,
        0.0,
    );
    assert!(eval(NodeKind::BezierValue, &[0.0, 1.0, 2.0, 3.0, f64::INFINITY]).is_err());

    let mut previous = eval(NodeKind::BezierValue, &[0.0, 1.0, 2.0, 3.0, 0.0]).unwrap();
    for step in 1..=1000 {
        let t = step as f64 / 1000.0;
        let current = eval(NodeKind::BezierValue, &[0.0, 1.0, 2.0, 3.0, t]).unwrap();
        assert!(current >= previous, "Bezier value regressed at t={t}");
        previous = current;
    }
}
