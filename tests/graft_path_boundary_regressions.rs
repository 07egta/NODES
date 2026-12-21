//! Independent Graft compatibility and stress fixtures.
//! Kept separate from the scratch-path implementation in PR #1189.
//! Native GH1 runtime comparison remains a manual compatibility gate.
use nodes::data_tree::{MAX_DEPTH, graft, validate_path};
use nodes::model::{MAX_ITEMS, Tree, Value};
use std::collections::BTreeMap;

fn tree(branches: impl IntoIterator<Item = (Vec<u32>, Vec<Value>)>) -> Tree {
    Tree {
        branches: branches.into_iter().collect(),
    }
}

fn numbers(count: usize) -> Vec<Value> {
    (0..count)
        .map(|index| Value::Number(index as f64))
        .collect()
}

#[test]
fn empty_tree_and_explicit_empty_paths_are_distinct() {
    assert!(graft(&Tree::default()).unwrap().branches.is_empty());
    let original = tree([(vec![0, 1], vec![]), (vec![3; MAX_DEPTH], vec![])]);
    assert_eq!(graft(&original).unwrap(), original);
}

#[test]
fn deep_parent_paths_generate_exact_children_until_limit() {
    for depth in [1, 2, MAX_DEPTH - 1] {
        let parent = (0..depth).map(|i| i as u32).collect::<Vec<_>>();
        let output = graft(&tree([(parent.clone(), numbers(2))])).unwrap();
        assert_eq!(output.item_count(), 2);
        for i in 0..2 {
            let mut child = parent.clone();
            child.push(i as u32);
            assert_eq!(output.branches[&child], vec![Value::Number(i as f64)]);
        }
    }
    let too_deep = tree([(vec![1; MAX_DEPTH], numbers(1))]);
    assert!(graft(&too_deep).is_err());
    assert!(graft(&tree([(vec![1; MAX_DEPTH + 1], vec![])])).is_err());
}

#[test]
fn signed_index_boundaries_preserve_paths_and_reject_invalid_ones() {
    let max = i32::MAX as u32;
    for prefix in [vec![0], vec![max], vec![0, max]] {
        assert!(validate_path(&prefix).is_ok());
        let output = graft(&tree([(prefix.clone(), numbers(2))])).unwrap();
        let mut first = prefix.clone();
        first.push(0);
        let mut second = prefix;
        second.push(1);
        assert_eq!(output.branches[&first], vec![Value::Number(0.)]);
        assert_eq!(output.branches[&second], vec![Value::Number(1.)]);
    }
    assert!(validate_path(&[max + 1]).is_err());
    assert!(graft(&tree([(vec![max + 1], vec![])])).is_err());
    assert!(graft(&tree([(vec![u32::MAX], numbers(1))])).is_err());
}

#[test]
fn prefix_collisions_do_not_drop_or_reorder_items() {
    let original = tree([
        (vec![1], vec![Value::Number(8.), Value::Number(9.)]),
        (vec![1, 0], vec![]),
        (vec![1, 1], vec![Value::Number(10.)]),
        (vec![2], vec![]),
    ]);
    let output = graft(&original).unwrap();
    assert_eq!(
        output.branches,
        BTreeMap::from([
            (vec![1, 0], vec![Value::Number(8.)]),
            (vec![1, 1], vec![Value::Number(9.)]),
            (vec![1, 1, 0], vec![Value::Number(10.)]),
            (vec![2], vec![]),
        ])
    );
}

#[test]
fn maximal_item_list_is_bounded_and_retains_every_value() {
    // A single source branch and MAX_ITEMS distinct destination branches.
    let output = graft(&tree([(vec![7], numbers(MAX_ITEMS))])).unwrap();
    assert_eq!(output.item_count(), MAX_ITEMS);
    assert_eq!(output.branches.len(), MAX_ITEMS);
    for i in [0, 1, MAX_ITEMS / 2, MAX_ITEMS - 1] {
        assert_eq!(
            output.branches[&vec![7, i as u32]],
            vec![Value::Number(i as f64)]
        );
    }
    assert!(graft(&tree([(vec![7], numbers(MAX_ITEMS + 1))])).is_err());
}

#[test]
fn graft_keeps_negative_zero_and_heterogeneous_payloads() {
    let original = tree([(
        vec![4],
        vec![
            Value::Number(-0.),
            Value::Number(0.),
            Value::Point([1., 2., 3.]),
        ],
    )]);
    let out = graft(&original).unwrap();
    assert_eq!(
        out.branches[&vec![4, 0]][0].number().unwrap().to_bits(),
        (-0.0f64).to_bits()
    );
    assert_eq!(
        out.branches[&vec![4, 1]][0].number().unwrap().to_bits(),
        0.0f64.to_bits()
    );
    assert_eq!(out.branches[&vec![4, 2]], vec![Value::Point([1., 2., 3.])]);
}
