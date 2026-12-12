//! Executable mathematical contract fixture, NOT a NODES complex node implementation.
//! The reference is deliberately test-only until Value/DataType and port contracts exist.

use serde::Deserialize;

#[derive(Deserialize)]
struct Case {
    id: String,
    op: String,
    input: Vec<f64>,
    expected: Option<Vec<f64>>,
    error: Option<String>,
    #[serde(default)]
    zero_atol: f64,
}

// Reference for the fixture's specified range, not a general robust complex kernel.
// Balanced extreme quotients scale the divisor before squaring. Extreme mixed-scale
// cancellation and correctly rounded subnormal products need a production design.
fn reference(op: &str, input: &[f64]) -> Result<Vec<f64>, &'static str> {
    if input.iter().any(|value| !value.is_finite()) {
        return Err("non_finite_input");
    }
    let result = match (op, input) {
        ("create" | "components", [a, b]) => vec![*a, *b],
        ("add", [a, b, c, d]) => vec![a + c, b + d],
        ("sub", [a, b, c, d]) => vec![a - c, b - d],
        ("mul", [a, b, c, d]) => vec![a * c - b * d, a * d + b * c],
        ("div", [a, b, c, d]) => {
            let scale = c.abs().max(d.abs());
            if scale == 0.0 {
                return Err("division_by_zero");
            }
            let (x, y) = (c / scale, d / scale);
            let (u, v) = (a / scale, b / scale);
            let denominator = x * x + y * y;
            vec![(u * x + v * y) / denominator, (v * x - u * y) / denominator]
        }
        ("conj", [a, b]) => vec![*a, -*b],
        ("modulus", [a, b]) => vec![a.hypot(*b)],
        ("argument" | "to_polar", [a, b]) => {
            if *a == 0.0 && *b == 0.0 {
                return Err("undefined_argument");
            }
            let angle = b.atan2(*a);
            if op == "argument" {
                vec![angle]
            } else {
                vec![a.hypot(*b), angle]
            }
        }
        ("from_polar", [radius, angle]) => {
            if *radius < 0.0 {
                return Err("negative_radius");
            }
            vec![radius * angle.cos(), radius * angle.sin()]
        }
        _ => return Err("invalid_fixture_operation"),
    };
    if result.iter().all(|value| value.is_finite()) {
        Ok(result)
    } else {
        Err("non_finite_result")
    }
}

#[test]
fn independent_complex_analytical_cases() {
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("fixtures/complex_maths_contract.json")).unwrap();
    let mut ids = std::collections::BTreeSet::new();
    for case in &cases {
        assert!(ids.insert(&case.id), "duplicate fixture ID: {}", case.id);
        assert!(case.zero_atol.is_finite() && case.zero_atol >= 0.0);
        let actual = reference(&case.op, &case.input);
        match (case.expected.as_deref(), case.error.as_deref()) {
            (Some(expected), None) => {
                let actual = actual.unwrap_or_else(|e| panic!("{}: {e}", case.id));
                assert_eq!(actual.len(), expected.len(), "{}", case.id);
                for (actual, expected) in actual.iter().zip(expected) {
                    assert!(actual.is_finite() && expected.is_finite());
                    let close = if *expected == 0.0 {
                        actual.abs() <= case.zero_atol
                    } else {
                        (actual / expected - 1.0).abs() <= 2e-14
                    };
                    assert!(close, "{}: {actual:e} != {expected:e}", case.id);
                }
            }
            (None, Some(error)) => assert_eq!(actual, Err(error), "{}", case.id),
            _ => panic!("{}: require exactly one expected result or error", case.id),
        }
    }
    assert!(!cases.is_empty());
}

#[test]
fn reference_nonfinite_inputs_are_rejected() {
    for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for (op, input) in [
            ("create", vec![invalid, 0.0]),
            ("components", vec![0.0, invalid]),
            ("add", vec![0.0, 0.0, invalid, 0.0]),
            ("sub", vec![0.0, 0.0, 0.0, invalid]),
            ("mul", vec![invalid, 0.0, 1.0, 0.0]),
            ("div", vec![1.0, 0.0, 1.0, invalid]),
            ("conj", vec![0.0, invalid]),
            ("modulus", vec![invalid, 0.0]),
            ("argument", vec![0.0, invalid]),
            ("to_polar", vec![invalid, 0.0]),
            ("from_polar", vec![1.0, invalid]),
        ] {
            assert_eq!(reference(op, &input), Err("non_finite_input"), "{op}");
        }
    }
}

#[test]
fn reference_signed_zero_branch_cut_and_polar_round_trip() {
    use std::f64::consts::PI;
    assert_eq!(reference("argument", &[-2.0, 0.0]), Ok(vec![PI]));
    assert_eq!(reference("argument", &[-2.0, -0.0]), Ok(vec![-PI]));
    assert_eq!(
        reference("div", &[1.0, 2.0, -0.0, 0.0]),
        Err("division_by_zero")
    );
    for z in [[3.0, 4.0], [-3.0, 4.0], [-3.0, -4.0], [3.0, -4.0]] {
        let polar = reference("to_polar", &z).unwrap();
        let result = reference("from_polar", &polar).unwrap();
        for (actual, expected) in result.iter().zip(z) {
            assert!((actual / expected - 1.0).abs() <= 2e-14);
        }
    }
}
