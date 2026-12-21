//! Independent compatibility fixtures for the five binary set-algebra nodes.
//! These tests intentionally do not exercise Create Set, Duplicate Detection,
//! Member Index, or Cull Duplicates.
use crate::model::{NodeKind as K, Value};

fn numbers(values: &[f64]) -> Vec<Value> {
    values.iter().copied().map(Value::Number).collect()
}

fn evaluate_result(kind: K, a: &[Value], b: &[Value]) -> Result<Vec<Value>, String> {
    let inputs = [a, b];
    match kind {
        K::SetSymmetricDifference | K::SetIsSubset => {
            crate::gh_gaps2::run_list(kind, &inputs, &|| false)
        }
        _ => crate::math_nodes::run_list(kind, &inputs, &|| false),
    }
}

fn evaluate(kind: K, a: &[Value], b: &[Value]) -> Vec<Value> {
    evaluate_result(kind, a, b).expect("set-algebra fixture should evaluate")
}

#[test]
fn reference_fixture_checks_membership_order_and_duplicate_suppression() {
    let a = numbers(&[4.0, 1.0, 4.0, 2.0, 1.0, 8.0]);
    let b = numbers(&[2.0, 5.0, 5.0, 1.0, 6.0]);

    assert_eq!(
        evaluate(K::SetUnion, &a, &b),
        numbers(&[4.0, 1.0, 2.0, 8.0, 5.0, 6.0])
    );
    assert_eq!(evaluate(K::SetIntersection, &a, &b), numbers(&[1.0, 2.0]));
    assert_eq!(evaluate(K::SetDifference, &a, &b), numbers(&[4.0, 8.0]));
    assert_eq!(
        evaluate(K::SetSymmetricDifference, &a, &b),
        numbers(&[4.0, 8.0, 5.0, 6.0])
    );

    // SubSet's A input is the superset and B is the candidate subset.
    let subset = numbers(&[2.0, 1.0, 2.0]);
    assert_eq!(evaluate(K::SetIsSubset, &a, &subset), numbers(&[1.0]));
    assert_eq!(evaluate(K::SetIsSubset, &a, &b), numbers(&[0.0]));
}

#[test]
fn exact_numeric_equality_has_no_tolerance_and_normalizes_signed_zero() {
    let next_after_one = f64::from_bits(1.0_f64.to_bits() + 1);
    let a = vec![
        Value::Number(1.0),
        Value::Number(next_after_one),
        Value::Number(-0.0),
        Value::Number(0.0),
        Value::Number(1.0),
    ];
    let b = vec![
        Value::Number(next_after_one),
        Value::Number(2.0),
        Value::Number(0.0),
        Value::Number(2.0),
    ];

    assert_eq!(
        evaluate(K::SetUnion, &a, &b),
        vec![
            Value::Number(1.0),
            Value::Number(next_after_one),
            Value::Number(-0.0),
            Value::Number(2.0),
        ]
    );
    assert_eq!(
        evaluate(K::SetIntersection, &a, &b),
        vec![Value::Number(next_after_one), Value::Number(-0.0)]
    );
    assert_eq!(evaluate(K::SetDifference, &a, &b), numbers(&[1.0]));
    assert_eq!(
        evaluate(K::SetSymmetricDifference, &a, &b),
        numbers(&[1.0, 2.0])
    );
    let contained = [Value::Number(next_after_one), Value::Number(0.0)];
    let not_contained = [Value::Number(next_after_one), Value::Number(2.0)];
    assert_eq!(evaluate(K::SetIsSubset, &a, &contained), numbers(&[1.0]));
    assert_eq!(
        evaluate(K::SetIsSubset, &a, &not_contained),
        numbers(&[0.0])
    );
}

#[test]
fn point_membership_does_not_apply_an_implicit_coordinate_tolerance() {
    let next_after_one = f64::from_bits(1.0_f64.to_bits() + 1);
    let a = [Value::Point([1.0, 0.0, 0.0])];
    let b = [Value::Point([next_after_one, 0.0, 0.0])];

    assert_eq!(
        evaluate(K::SetUnion, &a, &b),
        vec![
            Value::Point([1.0, 0.0, 0.0]),
            Value::Point([next_after_one, 0.0, 0.0]),
        ]
    );
    assert!(evaluate(K::SetIntersection, &a, &b).is_empty());
    assert_eq!(evaluate(K::SetDifference, &a, &b), vec![a[0].clone()]);
    assert_eq!(
        evaluate(K::SetSymmetricDifference, &a, &b),
        vec![a[0].clone(), b[0].clone()]
    );
    assert_eq!(evaluate(K::SetIsSubset, &a, &b), numbers(&[0.0]));
}

#[test]
fn different_value_variants_are_distinct_members() {
    let point = Value::Point([1.0, 0.0, 0.0]);
    let other_point = Value::Point([0.0, 0.0, 0.0]);
    let a = vec![Value::Number(1.0), point.clone(), Value::Number(2.0)];
    let b = vec![point.clone(), Value::Number(1.0), other_point.clone()];

    assert_eq!(
        evaluate(K::SetUnion, &a, &b),
        vec![
            Value::Number(1.0),
            point.clone(),
            Value::Number(2.0),
            other_point.clone(),
        ]
    );
    assert_eq!(
        evaluate(K::SetIntersection, &a, &b),
        vec![Value::Number(1.0), point.clone()]
    );
    assert_eq!(evaluate(K::SetDifference, &a, &b), numbers(&[2.0]));
    assert_eq!(
        evaluate(K::SetSymmetricDifference, &a, &b),
        vec![Value::Number(2.0), other_point]
    );
    assert_eq!(evaluate(K::SetIsSubset, &a, &b), numbers(&[0.0]));
}

#[test]
fn empty_inputs_follow_set_identities_and_vacuous_subset_truth() {
    let values = numbers(&[3.0, 3.0, 1.0]);
    let unique_values = numbers(&[3.0, 1.0]);

    assert_eq!(evaluate(K::SetUnion, &[], &values), unique_values);
    assert_eq!(evaluate(K::SetUnion, &values, &[]), unique_values);
    assert!(evaluate(K::SetIntersection, &[], &values).is_empty());
    assert!(evaluate(K::SetIntersection, &values, &[]).is_empty());
    assert_eq!(evaluate(K::SetDifference, &values, &[]), unique_values);
    assert!(evaluate(K::SetDifference, &[], &values).is_empty());
    assert_eq!(
        evaluate(K::SetSymmetricDifference, &[], &values),
        unique_values
    );
    assert_eq!(
        evaluate(K::SetSymmetricDifference, &values, &[]),
        unique_values
    );
    assert_eq!(evaluate(K::SetIsSubset, &values, &[]), numbers(&[1.0]));
    assert_eq!(evaluate(K::SetIsSubset, &[], &[]), numbers(&[1.0]));
    assert_eq!(evaluate(K::SetIsSubset, &[], &values), numbers(&[0.0]));
}

#[test]
fn non_finite_numeric_members_are_rejected_by_all_set_algebra_nodes() {
    let invalid = [Value::Number(f64::NAN)];
    let kinds = [
        K::SetUnion,
        K::SetIntersection,
        K::SetDifference,
        K::SetSymmetricDifference,
        K::SetIsSubset,
    ];

    for kind in kinds {
        assert!(evaluate_result(kind, &invalid, &[]).is_err());
    }
    let invalid_point = [Value::Point([0.0, f64::INFINITY, 0.0])];
    assert!(evaluate_result(K::SetUnion, &invalid_point, &[]).is_err());
}

#[test]
fn set_algebra_results_respect_the_existing_output_budget() {
    let a = numbers(&[1.0, 2.0, 3.0]);
    assert!(super::run(K::SetUnion, &a, &[], 2, &|| false).is_err());
    assert!(super::run(K::SetIntersection, &a, &a, 2, &|| false).is_err());
    assert!(super::run(K::SetDifference, &a, &[], 2, &|| false).is_err());
    let b = numbers(&[4.0, 5.0, 6.0]);
    assert!(super::run(K::SetSymmetricDifference, &a, &b, 5, &|| false).is_err());
    assert!(super::run(K::SetIsSubset, &a, &[], 0, &|| false).is_err());
}
