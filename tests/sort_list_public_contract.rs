use nodes::model::{NodeKind, Tree, Value};
use nodes::sort_list::solve;

fn numbers(values: &[f64]) -> Vec<Value> {
    values.iter().copied().map(Value::Number).collect()
}

fn branch(values: Vec<Value>) -> Tree {
    tree(&[(vec![0], values)])
}

fn tree(entries: &[(Vec<u32>, Vec<Value>)]) -> Tree {
    Tree {
        branches: entries.iter().cloned().collect(),
    }
}

#[test]
fn keys_only_and_default_optional_output() {
    let keys = branch(numbers(&[10., -2., 2., 0., -5.5]));
    assert_eq!(
        solve(&keys, &[], &|| false).unwrap(),
        vec![branch(numbers(&[-5.5, -2., 0., 2., 10.])), Tree::default()]
    );
    // Old key-only entry point remains available and numeric.
    assert_eq!(
        nodes::gh_nodes::run_list(
            NodeKind::SortList,
            &[&numbers(&[10., -2., 2., 0., -5.5])],
            &|| false,
        )
        .unwrap(),
        numbers(&[-5.5, -2., 0., 2., 10.])
    );
}

#[test]
fn additional_lists_use_the_same_key_permutation_not_their_own_order() {
    let keys = branch(numbers(&[3., 1., 4., 2.]));
    let a = branch(numbers(&[100., 200., 300., 400.]));
    let p = Value::Point([9., 0., 1.]);
    let q = Value::Point([1., 2., 3.]);
    let b = branch(vec![
        p.clone(),
        Value::Number(8.),
        q.clone(),
        Value::Number(1.),
    ]);
    let c = branch(numbers(&[5., 9., 2., 7.]));
    let before = [keys.clone(), a.clone(), b.clone(), c.clone()];
    assert_eq!(
        solve(&keys, &[Some(&a), Some(&b), Some(&c)], &|| false).unwrap(),
        vec![
            branch(numbers(&[1., 2., 3., 4.])),
            branch(numbers(&[200., 400., 100., 300.])),
            branch(vec![Value::Number(8.), Value::Number(1.), p, q]),
            branch(numbers(&[9., 7., 5., 2.])),
        ]
    );
    assert_eq!([keys, a, b, c], before);
}

#[test]
fn duplicate_keys_keep_pairs_and_existing_stable_order_including_signed_zero() {
    let keys = branch(numbers(&[2., 0., 2., -0., 1., 2.]));
    let a = branch(numbers(&[10., 11., 12., 13., 14., 15.]));
    let b = branch(numbers(&[90., 89., 88., 87., 86., 85.]));
    let result = solve(&keys, &[Some(&a), Some(&b)], &|| false).unwrap();
    // Stable ties are a legacy NODES policy, NOT a claim about GH tie order.
    assert_eq!(result[0], branch(numbers(&[0., -0., 1., 2., 2., 2.])));
    assert_eq!(result[1], branch(numbers(&[11., 13., 14., 10., 12., 15.])));
    assert_eq!(result[2], branch(numbers(&[89., 87., 86., 90., 88., 85.])));
    let bits: Vec<_> = result[0].branches[&vec![0]]
        .iter()
        .map(|value| value.number().unwrap().to_bits())
        .collect();
    assert_eq!(bits[0], 0.0_f64.to_bits());
    assert_eq!(bits[1], (-0.0_f64).to_bits());

    // Independently pin the saved legacy values-only operation.
    assert_eq!(
        nodes::gh_gaps2::run_list(
            NodeKind::SetSortByKeys,
            &[&a.branches[&vec![0]], &keys.branches[&vec![0]]],
            &|| false,
        )
        .unwrap(),
        numbers(&[11., 13., 14., 10., 12., 15.])
    );
}

#[test]
fn sparse_empty_branches_and_unconnected_slots_are_distinct() {
    let keys = tree(&[
        (vec![2, 7], numbers(&[4., 1.])),
        (vec![9], vec![]),
        (vec![12], numbers(&[3.])),
    ]);
    let b = tree(&[
        (vec![2, 7], numbers(&[50., 60.])),
        (vec![9], vec![]),
        (vec![12], numbers(&[70.])),
    ]);
    let expected_keys = tree(&[
        (vec![2, 7], numbers(&[1., 4.])),
        (vec![9], vec![]),
        (vec![12], numbers(&[3.])),
    ]);
    let expected_b = tree(&[
        (vec![2, 7], numbers(&[60., 50.])),
        (vec![9], vec![]),
        (vec![12], numbers(&[70.])),
    ]);
    assert_eq!(
        solve(&keys, &[None, Some(&b), None], &|| false).unwrap(),
        vec![
            expected_keys.clone(),
            Tree::default(),
            expected_b,
            Tree::default()
        ]
    );
    assert_eq!(
        solve(&keys, &[], &|| false).unwrap(),
        vec![expected_keys, Tree::default()]
    );
    let empty = tree(&[(vec![5, 8], vec![])]);
    assert_eq!(
        solve(&empty, &[Some(&empty)], &|| false).unwrap(),
        vec![empty.clone(), empty]
    );
    let missing = Tree::default();
    assert_eq!(
        solve(&missing, &[Some(&missing)], &|| false).unwrap(),
        vec![Tree::default(), Tree::default()]
    );
}

#[test]
fn mismatched_lengths_fail_even_if_later_list_or_empty_branch_is_wrong() {
    let keys = branch(numbers(&[3., 1., 2.]));
    let a = branch(numbers(&[10., 20., 30.]));
    for bad in [
        branch(numbers(&[8.])),
        branch(numbers(&[8., 9., 10., 11.])),
        branch(vec![]),
        Tree::default(),
    ] {
        assert!(solve(&keys, &[Some(&a), Some(&bad)], &|| false).is_err());
    }
    let empty_keys = branch(vec![]);
    assert!(solve(&empty_keys, &[Some(&a)], &|| false).is_err());

    let keys = tree(&[(vec![1], numbers(&[2., 1.])), (vec![3], vec![])]);
    let bad = tree(&[(vec![1], numbers(&[8., 9.])), (vec![3], numbers(&[10.]))]);
    assert!(solve(&keys, &[Some(&bad)], &|| false).is_err());
}

#[test]
fn finite_numeric_keys_only_and_input_slot_limit() {
    for bad in [
        Value::Point([1., 0., 0.]),
        Value::Number(f64::NAN),
        Value::Number(f64::INFINITY),
        Value::Number(f64::NEG_INFINITY),
    ] {
        assert!(solve(&branch(vec![bad]), &[], &|| false).is_err());
    }
    let keys = branch(numbers(&[3., 1.]));
    assert!(solve(&keys, &[None; 64], &|| false).is_err());
    let result = solve(&keys, &[None; 63], &|| false).unwrap();
    assert_eq!(result.len(), 64);
    assert_eq!(result[0], branch(numbers(&[1., 3.])));
    assert!(result[1..].iter().all(|tree| tree.branches.is_empty()));
    assert!(solve(&keys, &[], &|| true).is_err());
}
