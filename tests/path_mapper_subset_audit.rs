//! Baseline of the restricted Path Mapper on 2026-12-09 main.
//! Intentional syntax expansions must update the baseline and compatibility note.

use nodes::data_tree::path_mapper;
use nodes::model::{Tree, Value};

fn numbers(branches: &[(&[u32], &[f64])]) -> Tree {
    Tree {
        branches: branches
            .iter()
            .map(|(path, items)| {
                (
                    path.to_vec(),
                    items.iter().copied().map(Value::Number).collect(),
                )
            })
            .collect(),
    }
}

#[test]
fn literal_filter_and_target_expansion_preserve_nonmatching_paths() {
    let input = numbers(&[
        (&[2, 10], &[30., 31.]),
        (&[2, 2], &[10., 11.]),
        (&[3, 2], &[20.]),
        (&[2], &[40.]),
    ]);
    let output = path_mapper(&input, " {02;Z} -> {7;Z;Z} ").unwrap();
    assert_eq!(
        output,
        numbers(&[
            (&[2], &[40.]),
            (&[3, 2], &[20.]),
            (&[7, 2, 2], &[10., 11.]),
            (&[7, 10, 10], &[30., 31.]),
        ])
    );
    assert_eq!(
        output.branches.keys().cloned().collect::<Vec<_>>(),
        vec![vec![2], vec![3, 2], vec![7, 2, 2], vec![7, 10, 10]]
    );
}

#[test]
fn reordered_paths_then_collapsed_paths_use_each_stage_source_order() {
    let input = numbers(&[
        (&[10, 1], &[100., 101.]),
        (&[2, 3], &[20., 21.]),
        (&[2, 1], &[10., 11.]),
    ]);
    let swapped = path_mapper(&input, "{A;B}->{B;A}").unwrap();
    assert_eq!(
        swapped,
        numbers(&[
            (&[1, 2], &[10., 11.]),
            (&[1, 10], &[100., 101.]),
            (&[3, 2], &[20., 21.]),
        ])
    );
    assert_eq!(
        path_mapper(&swapped, "{A;B}->{0}").unwrap(),
        numbers(&[(&[0], &[10., 11., 100., 101., 20., 21.])])
    );
    assert_eq!(
        path_mapper(&input, "{A;B}->{0}").unwrap(),
        numbers(&[(&[0], &[10., 11., 20., 21., 100., 101.])])
    );
}

#[test]
fn empty_input_does_not_bypass_mask_validation() {
    let empty = numbers(&[]);
    let nonempty = numbers(&[(&[1, 2], &[5.])]);
    assert_eq!(path_mapper(&empty, "{A;B}->{B}").unwrap(), empty);
    assert_eq!(
        path_mapper(&nonempty, "{9;A}->{A}").unwrap(),
        nonempty
    );
    for rule in [
        "{}->{0}",
        "{A;B}->{}",
        "{A;B}->{A;;B}",
        "{A;B}->{A;}",
        "{A;B}->{A}->{B}",
        "{A;B}->{C}",
        "{A;B}->{A}|{9;A}->{Z}",
        "{*;B}->{B}",
        "{a;B}->{B}",
        "{A;B} -> {+1}",
    ] {
        assert!(path_mapper(&empty, rule).is_err(), "empty: {rule}");
        assert!(
            path_mapper(&nonempty, rule).is_err(),
            "nonempty: {rule}"
        );
    }
}

#[test]
fn documented_gh_expressions_are_not_current_subset_successes() {
    let input = numbers(&[(&[1, 2], &[4., 5.])]);
    // Baseline observations, not a permanent ban on GH-compatible expansion.
    // Update these assertions when the dedicated expansion (PR #1552) lands.
    for rule in [
        "{A;B}->{A+1;B}",
        "{A;B}->{item_count}",
        "{A;B}->{path_count}",
        "{A;B}->{path_index}",
        "{A;B}(i)->{A;B;i}",
        "{A;B}(i)->{A;i}(B)",
        "{A;B}->{A;B}(0)",
    ] {
        assert!(path_mapper(&input, rule).is_err(), "{rule}");
    }
}

#[test]
fn mask_byte_budget_includes_outer_whitespace() {
    let input = numbers(&[(&[1], &[9.])]);
    let base = "{A}->{A}";
    let at_limit = format!("{base}{}", " ".repeat(1024 - base.len()));
    assert_eq!(at_limit.len(), 1024);
    assert_eq!(path_mapper(&input, &at_limit).unwrap(), input);
    assert!(path_mapper(&input, &(at_limit + " ")).is_err());
}
