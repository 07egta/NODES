//! Scale fixtures for the existing public branch-local duplicate-removal dispatch.
//! No production code, node registry, graph item budget or equality policy is changed.
//!
//! Normal checks: cargo test --locked --test duplicate_removal_scale
//! Explicit load run (one test thread, timings printed):
//! cargo test --locked --release --test duplicate_removal_scale -- --ignored --nocapture --test-threads=1
//! Reuse the same file on the future integrated main to compare timings on the
//! same machine/profile. These are diagnostic wall times, not CI speed thresholds.
//! Direct branch dispatch bypasses graph input budgets; a million input items
//! here is not a claim that the UI or graph evaluator can accept that size.
use nodes::gh_gaps2;
use nodes::math_nodes;
use nodes::model::{MAX_ITEMS, NodeKind as K, Value};
use std::time::Instant;

fn exact_set_case(count: usize, unique: usize) {
    assert!(unique.is_power_of_two());
    assert!(unique <= MAX_ITEMS && count >= unique);
    // An odd multiplier permutes all residues modulo a power of two.
    // Reverse numeric order ensures an ordered set cannot sort the output.
    let value_at = |i: usize| {
        let residue = (i % unique * 73) % unique;
        if residue == unique - 1 {
            // Distinct bit patterns of zero must be considered equal. The
            // representative from the first cycle must keep its sign.
            if i < unique { -0.0 } else { 0.0 }
        } else {
            (unique - 1 - residue) as f64
        }
    };
    let input: Vec<Value> = (0..count).map(|i| Value::Number(value_at(i))).collect();
    let start = Instant::now();
    let result = math_nodes::run_list(K::CreateSet, &[&input], &|| false)
        .expect("Create Set must accept a finite branch within its output budget");
    let elapsed = start.elapsed();
    assert_eq!(result.len(), unique);
    for (i, value) in result.iter().enumerate() {
        let Value::Number(number) = value else {
            panic!("Create Set changed the value type");
        };
        assert_eq!(number.to_bits(), value_at(i).to_bits(), "output item {i}");
    }
    eprintln!("create_set input={count} unique={unique} elapsed={elapsed:?}");
}

fn point_at(group: usize) -> [f64; 3] {
    // A three-dimensional lattice with separation 4, so all original
    // representatives are analytically known to be outside tolerance 1.
    [
        4.0 * (group % 100) as f64 - 200.0,
        4.0 * ((group / 100) % 100) as f64 - 200.0,
        4.0 * (group / 10_000) as f64,
    ]
}

fn point_pair_case(count: usize) {
    assert!(count.is_multiple_of(2));
    let input: Vec<Value> = (0..count)
        .map(|i| {
            let mut p = point_at(i / 2);
            if i % 2 == 1 {
                p[0] += 0.5;
            }
            Value::Point(p)
        })
        .collect();
    let tolerance = [Value::Number(1.0)];
    let start = Instant::now();
    let result = gh_gaps2::run_list(K::PointCullDuplicates, &[&input, &tolerance], &|| false)
        .expect("point culling must accept finite lattice points");
    let elapsed = start.elapsed();
    assert_eq!(result.len(), count / 2);
    // Analytic expected representatives in original insertion order; no
    // production key, spatial index or quadratic oracle is reused here.
    for (i, value) in result.iter().enumerate() {
        assert_eq!(*value, Value::Point(point_at(i)), "output point {i}");
    }
    eprintln!(
        "point_cull_pairs input={count} unique={} elapsed={elapsed:?}",
        result.len()
    );
}

fn point_dense_case(count: usize) {
    let original = Value::Point([-0.75, -0.5, 0.25]);
    let input: Vec<Value> = (0..count)
        .map(|i| {
            if i % 2 == 0 {
                original.clone()
            } else {
                Value::Point([-0.25, -0.5, 0.25])
            }
        })
        .collect();
    let tolerance = [Value::Number(1.0)];
    let start = Instant::now();
    let result = gh_gaps2::run_list(K::PointCullDuplicates, &[&input, &tolerance], &|| false)
        .expect("dense point culling must preserve the first representative");
    let elapsed = start.elapsed();
    assert_eq!(result, vec![original]);
    eprintln!("point_cull_dense input={count} unique=1 elapsed={elapsed:?}");
}

#[test]
fn create_set_permuted_repeated_keys_preserve_order_and_zero_sign() {
    exact_set_case(4096, 1024);
    exact_set_case(MAX_ITEMS * 2, MAX_ITEMS);
}

#[test]
fn create_set_output_budget_remains_enforced() {
    let input: Vec<Value> = (0..=MAX_ITEMS).map(|i| Value::Number(i as f64)).collect();
    assert!(math_nodes::run_list(K::CreateSet, &[&input], &|| false).is_err());
}

#[test]
fn point_cull_sparse_pairs_and_dense_cluster() {
    point_pair_case(4096);
    point_dense_case(4096);
}

#[test]
#[ignore = "explicit release-mode scale run; not a routine CI timing gate"]
fn create_set_up_to_one_million_inputs() {
    for count in [10_000, 100_000, 1_000_000] {
        exact_set_case(count, 4096);
    }
    exact_set_case(1_000_000, MAX_ITEMS);
}

#[test]
#[ignore = "explicit release-mode scale run; direct branch dispatch, large memory"]
fn point_cull_up_to_one_million_inputs() {
    for count in [10_000, 100_000, 1_000_000] {
        point_pair_case(count);
        point_dense_case(count);
    }
}
