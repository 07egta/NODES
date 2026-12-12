//! Independent indexed-list edit expectations; no oracle calls production helpers.
use nodes::data_tree_nodes::run_list;
use nodes::model::{MAX_ITEMS, MAX_TOTAL_WEIGHT, NodeKind, Value};

fn nums(values: &[f64]) -> Vec<Value> {
    values.iter().copied().map(Value::Number).collect()
}

fn run(kind: NodeKind, ports: &[&[Value]]) -> Result<Vec<Value>, String> {
    run_list(kind, ports, MAX_ITEMS, MAX_TOTAL_WEIGHT, &|| false)
}

fn insert(list: &[f64], indices: &[f64], items: &[f64]) -> Result<Vec<Value>, String> {
    let list = nums(list);
    let indices = nums(indices);
    let items = nums(items);
    run(NodeKind::InsertItems, &[&list, &indices, &items])
}

fn replace(list: &[f64], indices: &[f64], items: &[f64], wrap: bool) -> Result<Vec<Value>, String> {
    let list = nums(list);
    let indices = nums(indices);
    let items = nums(items);
    let wrap = nums(&[if wrap { 1. } else { 0. }]);
    run(NodeKind::ReplaceItems, &[&list, &indices, &items, &wrap])
}

fn cull(list: &[f64], indices: &[f64], wrap: bool) -> Result<Vec<Value>, String> {
    let list = nums(list);
    let indices = nums(indices);
    let wrap = nums(&[if wrap { 1. } else { 0. }]);
    run(NodeKind::CullIndex, &[&list, &indices, &wrap])
}

// David Rutten, McNeel Forum, 2019-06-08: the insertion indices
// refer to the shortened INPUT list, not the final output positions.
#[test]
fn public_cull_then_insert_example_is_not_an_inverse() {
    let original = [10., 20., 30., 40., 50., 60.];
    let shortened = [20., 30., 50., 60.];
    assert_eq!(cull(&original, &[0., 3.], false).unwrap(), nums(&shortened));
    let expected = nums(&[7., 20., 30., 50., 8., 60.]);
    assert_eq!(insert(&shortened, &[0., 3.], &[7., 8.]).unwrap(), expected);
    assert_eq!(insert(&shortened, &[3., 0.], &[8., 7.]).unwrap(), expected);
}

#[test]
fn insertion_uses_original_positions_even_for_adjacent_unsorted_indices() {
    let list = [10., 20., 30., 40.];
    let expected = nums(&[10., 80., 20., 90., 30., 70., 40.]);
    assert_eq!(
        insert(&list, &[3., 1., 2.], &[70., 80., 90.]).unwrap(),
        expected
    );
    assert_eq!(
        insert(&list, &[1., 2., 3.], &[80., 90., 70.]).unwrap(),
        expected
    );
}

// Appending at length is documented. Tie order is a NODES regression
// contract; equal-index order still needs a native GH observation.
#[test]
fn insertion_preserves_generic_values_and_stable_same_gap_order() {
    let list = [Value::Number(10.), Value::Point([1., 2., 3.])];
    let items = [
        Value::Point([4., 5., 6.]),
        Value::Number(70.),
        Value::Number(80.),
        Value::Point([7., 8., 9.]),
    ];
    let indices = nums(&[2., 1., 2., 1.]);
    let actual = run(NodeKind::InsertItems, &[&list, &indices, &items]).unwrap();
    assert_eq!(
        actual,
        vec![
            Value::Number(10.),
            Value::Number(70.),
            Value::Point([7., 8., 9.]),
            Value::Point([1., 2., 3.]),
            Value::Point([4., 5., 6.]),
            Value::Number(80.),
        ]
    );
}

#[test]
fn replacement_uses_original_indices_and_keeps_unedited_slots() {
    let list = [10., 20., 30., 40.];
    let expected = nums(&[10., 80., 30., 70.]);
    assert_eq!(
        replace(&list, &[3., 1.], &[70., 80.], false).unwrap(),
        expected
    );
    assert_eq!(
        replace(&list, &[1., 3.], &[80., 70.], false).unwrap(),
        expected
    );
}

// Last edit wins is the current NODES contract, not certified GH tie parity.
#[test]
fn replacement_duplicate_indices_and_wrap_aliases_are_last_edit_wins() {
    let list = [10., 20., 30., 40.];
    let actual = replace(&list, &[2., 0., 2.], &[70., 80., 90.], false).unwrap();
    assert_eq!(actual, nums(&[80., 20., 90., 40.]));
    let actual = replace(&list, &[-1., 3., 7.], &[70., 80., 90.], true).unwrap();
    assert_eq!(actual, nums(&[10., 20., 30., 90.]));
}

#[test]
fn cull_indices_are_original_positions_and_duplicates_remove_once() {
    let list = [10., 20., 30., 40.];
    assert_eq!(cull(&list, &[3., 1., 1., 0.], false).unwrap(), nums(&[30.]));
    assert_eq!(cull(&list, &[0., 1., 3., 1.], false).unwrap(), nums(&[30.]));
    let actual = cull(&list, &[-1., 3., 7., -4., 4.], true).unwrap();
    assert_eq!(actual, nums(&[20., 30.]));
    assert!(cull(&list, &[3., 2., 1., 0.], false).unwrap().is_empty());
}

#[test]
fn nonwrapped_out_of_range_edits_return_errors_not_partial_results() {
    let list = [10., 20., 30., 40.];
    for bad in [-1., 4., 5.] {
        assert!(replace(&list, &[1., bad], &[70., 80.], false).is_err());
        assert!(cull(&list, &[1., bad], false).is_err());
    }
    // Insert permits length (append), unlike Replace/Cull.
    let actual = insert(&list, &[4.], &[70.]).unwrap();
    assert_eq!(actual, nums(&[10., 20., 30., 40., 70.]));
    for bad in [-1., 5.] {
        assert!(insert(&list, &[1., bad], &[70., 80.]).is_err());
    }
}

#[test]
fn invalid_numeric_indices_are_rejected_before_casting() {
    let list = [10., 20., 30.];
    for bad in [0.5, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(insert(&list, &[bad], &[70.]).is_err());
        for wrap in [false, true] {
            assert!(replace(&list, &[bad], &[70.], wrap).is_err());
            assert!(cull(&list, &[bad], wrap).is_err());
        }
    }
}

// Unequal payload lengths have not been verified on native GH. Preserve
// NODES repeat-last/ignore-extra behavior while this difference is audited.
#[test]
fn nodes_unequal_payload_lengths_have_explicit_literal_expectations() {
    let list = [10., 20., 30., 40.];
    let actual = insert(&list, &[1., 3., 0.], &[70., 80.]).unwrap();
    assert_eq!(actual, nums(&[80., 10., 70., 20., 30., 80., 40.]));
    let actual = replace(&list, &[1., 3., 0.], &[70., 80.], false).unwrap();
    assert_eq!(actual, nums(&[80., 70., 30., 80.]));
    let actual = insert(&list, &[1.], &[70., 80.]).unwrap();
    assert_eq!(actual, nums(&[10., 70., 20., 30., 40.]));
    let actual = replace(&list, &[1.], &[70., 80.], false).unwrap();
    assert_eq!(actual, nums(&[10., 70., 30., 40.]));
}

#[test]
#[ignore = "Insert Wrap input absent on audit base; run explicitly after port integration"]
fn public_insert_wrap_accepts_outside_indices() {
    // For length 3, +/-12 normalizes to 0 under either length or
    // length+1 wrapping; this deliberately does not settle the ambiguous gap boundary.
    let list = nums(&[10., 20., 30.]);
    let items = nums(&[70.]);
    let wrap = nums(&[1.]);
    for index in [-12., 12.] {
        let indices = nums(&[index]);
        let ports = [&list[..], &indices, &items, &wrap];
        let actual = run(NodeKind::InsertItems, &ports).unwrap();
        assert_eq!(actual, nums(&[70., 10., 20., 30.]));
    }
}
