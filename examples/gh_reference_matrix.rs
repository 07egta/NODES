//! Independent numeric expectations, not a Grasshopper executable oracle.
//! Run with cargo run --locked --release --example gh_reference_matrix.
use nodes::model::{NodeKind, Value};
use serde::Deserialize;
use serde_json::{Value as Json, json};
use std::collections::BTreeSet;

#[derive(Deserialize)]
struct Matrix {
    schema_version: u32,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    id: String,
    kind: String,
    mode: String,
    inputs: Vec<Vec<f64>>,
    expected: Vec<f64>,
    tolerance: f64,
    source: String,
    alternate: Option<Vec<f64>>,
}

fn fixture() -> Matrix {
    serde_json::from_str(include_str!(
        "../tests/fixtures/gh_reference_matrix_v1.json"
    ))
    .expect("valid checked-in reference matrix")
}

fn node_kind(name: &str) -> Result<NodeKind, String> {
    match name {
        "ListLength" => Ok(NodeKind::ListLength),
        "ReverseList" => Ok(NodeKind::ReverseList),
        "SortList" => Ok(NodeKind::SortList),
        "ListItem" => Ok(NodeKind::ListItem),
        "CullPattern" => Ok(NodeKind::CullPattern),
        "ShiftList" => Ok(NodeKind::ShiftList),
        "Bounds" => Ok(NodeKind::Bounds),
        "Negate" => Ok(NodeKind::Negate),
        "Floor" => Ok(NodeKind::Floor),
        "Ceiling" => Ok(NodeKind::Ceiling),
        "Exponential" => Ok(NodeKind::Exponential),
        "Degrees" => Ok(NodeKind::Degrees),
        "Radians" => Ok(NodeKind::Radians),
        "SinRadians" => Ok(NodeKind::SinRadians),
        "CosRadians" => Ok(NodeKind::CosRadians),
        "TanRadians" => Ok(NodeKind::TanRadians),
        "Root" => Ok(NodeKind::Root),
        "Logarithm" => Ok(NodeKind::Logarithm),
        "Factorial" => Ok(NodeKind::Factorial),
        "GhRange" => Ok(NodeKind::GhRange),
        _ => Err(format!("unknown node kind: {name}")),
    }
}

fn evaluate(case: &Case) -> Result<Vec<f64>, String> {
    let kind = node_kind(&case.kind)?;
    let inputs: Vec<Vec<Value>> = case
        .inputs
        .iter()
        .map(|values| values.iter().copied().map(Value::Number).collect())
        .collect();
    let cancel = || false;
    let output = match case.mode.as_str() {
        "list" => {
            let refs: Vec<&[Value]> = inputs.iter().map(Vec::as_slice).collect();
            nodes::gh_nodes::run_list(kind, &refs, &cancel)?
        }
        "item" => {
            if inputs.iter().any(|input| input.len() != 1) {
                return Err("item fixture must contain one number per input".into());
            }
            let refs: Vec<&Value> = inputs.iter().map(|input| &input[0]).collect();
            nodes::math_nodes::run_item(kind, &refs, &cancel)?
        }
        _ => return Err(format!("unknown evaluation mode: {}", case.mode)),
    };
    output
        .iter()
        .map(|value| {
            let n = value.number()?;
            if n.is_finite() {
                Ok(n)
            } else {
                Err("non-finite numeric output".into())
            }
        })
        .collect()
}

fn matches(actual: &[f64], expected: &[f64], tolerance: f64) -> bool {
    actual.len() == expected.len()
        && actual
            .iter()
            .zip(expected)
            .all(|(a, b)| a.is_finite() && (a - b).abs() <= tolerance)
}

fn report(matrix: &Matrix) -> Json {
    let mut ids = BTreeSet::new();
    let mut kinds = BTreeSet::new();
    let mut passed = 0;
    let mut conflicted = 0;
    let mut rows = Vec::new();
    assert_eq!(matrix.schema_version, 1);
    for case in &matrix.cases {
        assert!(ids.insert(&case.id), "duplicate case: {}", case.id);
        kinds.insert(&case.kind);
        assert!(case.tolerance.is_finite() && case.tolerance >= 0.0);
        let result = evaluate(case);
        let pass = result
            .as_ref()
            .is_ok_and(|actual| matches(actual, &case.expected, case.tolerance));
        passed += usize::from(pass);
        let alternative_match = case.alternate.as_ref().map(|expected| {
            result
                .as_ref()
                .is_ok_and(|actual| matches(actual, expected, case.tolerance))
        });
        if case.alternate.is_some() {
            conflicted += 1;
        }
        rows.push(json!({
            "id": case.id,
            "kind": case.kind,
            "source": case.source,
            "inputs": case.inputs,
            "expected": case.expected,
            "alternate_public_expectation": case.alternate,
            "absolute_tolerance": case.tolerance,
            "observed": result.as_ref().ok(),
            "error": result.as_ref().err(),
            "matches_primary": pass,
            "matches_alternative": alternative_match,
            "grasshopper_status": "NOT_RUN"
        }));
    }
    json!({
        "schema_version": matrix.schema_version,
        "source_sha": std::env::var("NODES_SOURCE_SHA").ok(),
        "scope": "numeric kernel outputs; not whole graph or Grasshopper compatibility",
        "node_kinds": kinds.len(),
        "cases": rows.len(),
        "primary_matches": passed,
        "primary_mismatches": rows.len() - passed,
        "public_direction_conflict_cases": conflicted,
        "grasshopper_measured_cases": 0,
        "grasshopper_compatibility_rate": null,
        "results": rows
    })
}

fn main() {
    let result = report(&fixture());
    println!("{}", serde_json::to_string_pretty(&result).unwrap());
    if result["primary_mismatches"].as_u64() != Some(0) {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_expectations_match_numeric_kernels() {
        let result = report(&fixture());
        assert_eq!(result["node_kinds"], 20);
        assert_eq!(result["cases"], 29);
        assert_eq!(result["public_direction_conflict_cases"], 6);
        assert_eq!(result["primary_mismatches"], 0, "{result:#}");
        assert_eq!(result["grasshopper_measured_cases"], 0);
        assert!(result["grasshopper_compatibility_rate"].is_null());
        for row in result["results"].as_array().unwrap() {
            if !row["alternate_public_expectation"].is_null() {
                assert_eq!(row["matches_alternative"], false, "{row:#}");
            }
        }
    }

    #[test]
    fn comparison_checks_order_cardinality_and_non_finite_values() {
        assert!(!matches(&[1.0, 2.0], &[2.0, 1.0], 0.0));
        assert!(!matches(&[1.0], &[1.0, 2.0], 0.0));
        assert!(!matches(&[f64::NAN], &[1.0], 1e-12));
        assert!(matches(&[], &[], 0.0));
    }
}
