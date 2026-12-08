//! Weave-specific exhaustion/cancellation regressions, separate from the
//! general stream-routing audit and the integral-selector persistence tests.
use nodes::{
    gh_sets::run_list,
    model::{NodeKind, Value},
};
use serde::Deserialize;
use std::cell::Cell;

#[derive(Deserialize)]
struct Fixture {
    cases: Vec<Case>,
    invalid_cases: Vec<InvalidCase>,
}

#[derive(Deserialize)]
struct Case {
    id: String,
    pattern_runs: Vec<(f64, usize)>,
    a: Vec<f64>,
    b: Vec<f64>,
    expected: Vec<f64>,
    max_stop_checks: usize,
}

#[derive(Deserialize)]
struct InvalidCase {
    id: String,
    pattern_runs: Vec<(f64, usize)>,
    error_contains: String,
}

fn fixture() -> Fixture {
    serde_json::from_str(include_str!("fixtures/weave-exhaustion.json")).unwrap()
}

fn numbers(values: &[f64]) -> Vec<Value> {
    values.iter().copied().map(Value::Number).collect()
}

fn pattern(runs: &[(f64, usize)]) -> Vec<Value> {
    runs.iter()
        .flat_map(|&(selector, count)| std::iter::repeat_n(Value::Number(selector), count))
        .collect()
}

#[test]
fn exhausted_streams_preserve_order_without_rescanning_the_pattern() {
    for case in fixture().cases {
        let calls = Cell::new(0);
        let stop = || {
            calls.set(calls.get() + 1);
            calls.get() > case.max_stop_checks
        };
        let actual = run_list(
            NodeKind::SetWeave,
            &[
                &pattern(&case.pattern_runs),
                &numbers(&case.a),
                &numbers(&case.b),
            ],
            &stop,
        );
        assert_eq!(actual, Ok(numbers(&case.expected)), "{}", case.id);
        assert!(calls.get() <= case.max_stop_checks, "{}", case.id);
    }
}

#[test]
fn validates_entire_pattern_even_when_both_streams_are_empty() {
    for case in fixture().invalid_cases {
        let error = run_list(
            NodeKind::SetWeave,
            &[&pattern(&case.pattern_runs), &[], &[]],
            &|| false,
        )
        .unwrap_err();
        assert!(error.contains(&case.error_contains), "{}: {error}", case.id);
    }
}

#[test]
fn cancellation_is_checked_during_selector_validation() {
    let pattern = vec![Value::Number(0.); 1024];
    let calls = Cell::new(0);
    let stop = || {
        calls.set(calls.get() + 1);
        calls.get() >= 3
    };
    assert_eq!(
        run_list(NodeKind::SetWeave, &[&pattern, &[], &[]], &stop),
        Err("計算を停止しました。".into())
    );
}

#[test]
fn cancellation_is_checked_while_copying_the_surviving_stream() {
    let pattern = numbers(&[0., 1.]);
    let b = vec![Value::Number(7.); 1024];
    let calls = Cell::new(0);
    let stop = || {
        calls.set(calls.get() + 1);
        calls.get() >= 4
    };
    assert_eq!(
        run_list(NodeKind::SetWeave, &[&pattern, &[], &b], &stop),
        Err("計算を停止しました。".into())
    );
}
