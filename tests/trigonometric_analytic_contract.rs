//! Analytic contracts for trigonometric and hyperbolic scalar nodes.
use std::f64::consts::{FRAC_PI_2, PI, TAU};

use nodes::{
    math_nodes,
    model::{NodeKind, Value},
};

fn eval(kind: NodeKind, x: f64) -> Result<f64, String> {
    let input = [Value::Number(x)];
    let refs = input.iter().collect::<Vec<_>>();
    let output = math_nodes::run_item(kind, &refs, &|| false)?;
    match output.as_slice() {
        [Value::Number(value)] => Ok(*value),
        other => Err(format!("expected one scalar output, got {other:?}")),
    }
}

fn eval2(kind: NodeKind, y: f64, x: f64) -> Result<f64, String> {
    let input = [Value::Number(y), Value::Number(x)];
    let refs = input.iter().collect::<Vec<_>>();
    let output = math_nodes::run_item(kind, &refs, &|| false)?;
    match output.as_slice() {
        [Value::Number(value)] => Ok(*value),
        other => Err(format!("expected one scalar output, got {other:?}")),
    }
}

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual:.17e} != {expected:.17e} (tol {tolerance:.3e})"
    );
}

#[test]
fn sine_and_cosine_use_radians_and_obey_period_and_extrema() {
    for x in [-5.2, -2.3, -0.7, 0.3, 1.2, 3.8] {
        close(
            eval(NodeKind::SinRadians, x).unwrap(),
            eval(NodeKind::SinRadians, x + TAU).unwrap(),
            2.0e-14,
        );
        close(
            eval(NodeKind::CosRadians, x).unwrap(),
            eval(NodeKind::CosRadians, x + TAU).unwrap(),
            2.0e-14,
        );
    }

    close(eval(NodeKind::SinRadians, 0.0).unwrap(), 0.0, 1.0e-15);
    close(eval(NodeKind::SinRadians, FRAC_PI_2).unwrap(), 1.0, 1.0e-15);
    close(
        eval(NodeKind::SinRadians, -FRAC_PI_2).unwrap(),
        -1.0,
        1.0e-15,
    );
    close(eval(NodeKind::SinRadians, PI).unwrap(), 0.0, 2.0e-15);
    close(eval(NodeKind::CosRadians, 0.0).unwrap(), 1.0, 1.0e-15);
    close(eval(NodeKind::CosRadians, PI).unwrap(), -1.0, 1.0e-15);
    close(eval(NodeKind::CosRadians, TAU).unwrap(), 1.0, 2.0e-15);
}

#[test]
fn tangent_has_pi_period_and_does_not_epsilon_reject_finite_near_pole_inputs() {
    for x in [-1.2, -0.4, 0.2, 1.0] {
        close(
            eval(NodeKind::TanRadians, x).unwrap(),
            eval(NodeKind::TanRadians, x + PI).unwrap(),
            3.0e-14,
        );
    }
    close(eval(NodeKind::TanRadians, PI / 4.0).unwrap(), 1.0, 1.0e-15);

    // PI / 2 is irrational and cannot be represented exactly by binary64.
    // Its rounded value and adjacent representable values are finite inputs.
    let rounded_pole = FRAC_PI_2;
    let near_pole_inputs = [
        f64::from_bits(rounded_pole.to_bits() - 1),
        rounded_pole,
        f64::from_bits(rounded_pole.to_bits() + 1),
        -f64::from_bits(rounded_pole.to_bits() - 1),
        -rounded_pole,
        -f64::from_bits(rounded_pole.to_bits() + 1),
    ];
    for x in near_pole_inputs {
        let value = eval(NodeKind::TanRadians, x).unwrap();
        assert!(value.is_finite(), "tan({x:.17e}) = {value}");
        assert!(
            value.abs() > 1.0e15,
            "expected a near-pole magnitude: {value}"
        );
    }
}

#[test]
fn inverse_trigonometric_functions_have_principal_ranges_and_domains() {
    close(eval(NodeKind::Asin, -1.0).unwrap(), -FRAC_PI_2, 1.0e-15);
    close(eval(NodeKind::Asin, 0.0).unwrap(), 0.0, 1.0e-15);
    close(eval(NodeKind::Asin, 0.5).unwrap(), PI / 6.0, 1.0e-15);
    close(eval(NodeKind::Asin, 1.0).unwrap(), FRAC_PI_2, 1.0e-15);

    close(eval(NodeKind::Acos, -1.0).unwrap(), PI, 1.0e-15);
    close(eval(NodeKind::Acos, 0.0).unwrap(), FRAC_PI_2, 1.0e-15);
    close(eval(NodeKind::Acos, 0.5).unwrap(), PI / 3.0, 1.0e-15);
    close(eval(NodeKind::Acos, 1.0).unwrap(), 0.0, 1.0e-15);

    close(eval(NodeKind::Atan, -1.0).unwrap(), -PI / 4.0, 1.0e-15);
    close(eval(NodeKind::Atan, 0.0).unwrap(), 0.0, 1.0e-15);
    close(eval(NodeKind::Atan, 1.0).unwrap(), PI / 4.0, 1.0e-15);
    close(eval(NodeKind::Atan, f64::MAX).unwrap(), FRAC_PI_2, 1.0e-15);
    close(
        eval(NodeKind::Atan, -f64::MAX).unwrap(),
        -FRAC_PI_2,
        1.0e-15,
    );

    for x in [
        1.0 + f64::EPSILON,
        -1.0 - f64::EPSILON,
        f64::NAN,
        f64::INFINITY,
    ] {
        assert!(eval(NodeKind::Asin, x).is_err(), "asin accepted {x}");
        assert!(eval(NodeKind::Acos, x).is_err(), "acos accepted {x}");
    }
    assert!(eval(NodeKind::Atan, f64::INFINITY).is_err());
}

#[test]
fn inverse_trig_numeric_controls_match_the_real_domain() {
    for kind in [NodeKind::Asin, NodeKind::Acos] {
        let spec = math_nodes::spec(kind).unwrap();
        assert_eq!(spec.inputs[0].min, -1.0);
        assert_eq!(spec.inputs[0].max, 1.0);
    }
}

#[test]
fn binary_atan2_preserves_quadrants_and_rejects_the_origin() {
    close(eval2(NodeKind::Atan2, 1.0, 1.0).unwrap(), PI / 4.0, 1.0e-15);
    close(
        eval2(NodeKind::Atan2, 1.0, -1.0).unwrap(),
        3.0 * PI / 4.0,
        1.0e-15,
    );
    close(
        eval2(NodeKind::Atan2, -1.0, -1.0).unwrap(),
        -3.0 * PI / 4.0,
        1.0e-15,
    );
    close(
        eval2(NodeKind::Atan2, -1.0, 1.0).unwrap(),
        -PI / 4.0,
        1.0e-15,
    );
    close(eval2(NodeKind::Atan2, 0.0, -1.0).unwrap(), PI, 1.0e-15);
    close(eval2(NodeKind::Atan2, -0.0, -1.0).unwrap(), -PI, 1.0e-15);
    assert!(eval2(NodeKind::Atan2, 0.0, 0.0).is_err());
}

#[test]
fn hyperbolic_functions_are_nonperiodic_with_expected_symmetry_and_extrema() {
    for x in [-4.0, -1.0, 0.0, 1.0, 4.0] {
        close(
            eval(NodeKind::Sinh, x).unwrap(),
            -eval(NodeKind::Sinh, -x).unwrap(),
            2.0e-14,
        );
        close(
            eval(NodeKind::Cosh, x).unwrap(),
            eval(NodeKind::Cosh, -x).unwrap(),
            2.0e-14,
        );
        close(
            eval(NodeKind::Tanh, x).unwrap(),
            -eval(NodeKind::Tanh, -x).unwrap(),
            2.0e-14,
        );
    }

    close(eval(NodeKind::Sinh, 0.0).unwrap(), 0.0, 0.0);
    close(eval(NodeKind::Cosh, 0.0).unwrap(), 1.0, 0.0);
    close(eval(NodeKind::Tanh, 0.0).unwrap(), 0.0, 0.0);
    let samples = [-4.0, -1.0, 0.0, 1.0, 4.0];
    for pair in samples.windows(2) {
        assert!(eval(NodeKind::Sinh, pair[0]).unwrap() < eval(NodeKind::Sinh, pair[1]).unwrap());
        assert!(eval(NodeKind::Tanh, pair[0]).unwrap() < eval(NodeKind::Tanh, pair[1]).unwrap());
    }
    let nonnegative = [0.0, 1.0, 4.0];
    for pair in nonnegative.windows(2) {
        assert!(eval(NodeKind::Cosh, pair[0]).unwrap() < eval(NodeKind::Cosh, pair[1]).unwrap());
    }
    assert!(eval(NodeKind::Tanh, -4.0).unwrap() > -1.0);
    assert!(eval(NodeKind::Tanh, 4.0).unwrap() < 1.0);
    close(eval(NodeKind::Tanh, 711.0).unwrap(), 1.0, 0.0);

    // sinh/cosh remain finite near the binary64 overflow boundary; the
    // scalar output contract rejects overflow rather than emitting infinity.
    assert!(eval(NodeKind::Sinh, 710.0).unwrap().is_finite());
    assert!(eval(NodeKind::Cosh, 710.0).unwrap().is_finite());
    assert!(eval(NodeKind::Sinh, 711.0).is_err());
    assert!(eval(NodeKind::Cosh, 711.0).is_err());
    assert!(eval(NodeKind::Sinh, -711.0).is_err());
    assert!(eval(NodeKind::Cosh, -711.0).is_err());
}
