//! Public-spec-derived expectations, not measurements from a Rhino executable.
//! https://grasshopperdocs.com/components/grasshoppersets/siftPattern.html
//! https://discourse.mcneel.com/t/how-to-pick-up-specific-items-from-a-list/64846/6
//! https://discourse.mcneel.com/t/logic-gates/106662/3
use nodes::data_tree::Slot::{Item, Missing, Null};
use nodes::gh_sets::sift::{
    DEFAULT_OUTPUT_COUNT, MAX_OUTPUT_COUNT, SiftList, sift_pattern_branch, sift_pattern_trees,
};
use nodes::model::{MAX_ITEMS, NodeKind, Tree, Value};
use std::collections::BTreeMap;

fn numbers(values: &[f64]) -> Vec<Value> {
    values.iter().copied().map(Value::Number).collect()
}

fn n(value: f64) -> nodes::data_tree::Slot<Value> {
    Item(Value::Number(value))
}

#[test]
fn default_two_outputs_preserve_positions_and_original_null() {
    let items = [n(10.), Null, n(30.), n(40.), n(50.)];
    let actual = sift_pattern_branch(
        &items,
        &numbers(&[1., 0.]),
        DEFAULT_OUTPUT_COUNT,
        &|| false,
    )
    .unwrap();
    assert_eq!(
        actual,
        [
            vec![Null, Null, Null, n(40.), Null],
            vec![n(10.), Null, n(30.), Null, n(50.)],
        ]
    );
}

#[test]
fn configured_count_not_pattern_maximum_and_combine_contract() {
    let point = Item(Value::Point([2., -1., 5.]));
    let items = [n(10.), point.clone(), n(30.), n(10.), Null];
    let actual = sift_pattern_branch(&items, &numbers(&[2., 0., 1.]), 4, &|| false).unwrap();
    assert_eq!(
        actual,
        [
            vec![Null, point, Null, Null, Null],
            vec![Null, Null, n(30.), Null, Null],
            vec![n(10.), Null, Null, n(10.), Null],
            vec![Null; 5],
        ]
    );
    // Combine Data's required contract for disjoint streams only. This is
    // an independent test oracle; no production Combine implementation here.
    let restored: SiftList = (0..items.len())
        .map(|index| {
            actual
                .iter()
                .map(|output| &output[index])
                .find(|slot| matches!(slot, Item(_)))
                .cloned()
                .unwrap_or(Null)
        })
        .collect();
    assert_eq!(restored, items);
}

#[test]
fn sparse_branches_empty_branch_and_restarted_pattern() {
    let list = Tree {
        branches: [
            (vec![2, 4], numbers(&[1., 2., 3.])),
            (vec![8], Vec::new()),
            (vec![9, 1], numbers(&[4., 5.])),
        ]
        .into(),
    };
    let pattern = Tree {
        branches: [(vec![0], numbers(&[1., 0.]))].into(),
    };
    let actual = sift_pattern_trees(&list, &pattern, 3, &|| false).unwrap();
    assert_eq!(
        actual,
        [
            BTreeMap::from([
                (vec![2, 4], vec![Null, n(2.), Null]),
                (vec![8], vec![]),
                (vec![9, 1], vec![Null, n(5.)]),
            ]),
            BTreeMap::from([
                (vec![2, 4], vec![n(1.), Null, n(3.)]),
                (vec![8], vec![]),
                (vec![9, 1], vec![n(4.), Null]),
            ]),
            BTreeMap::from([
                (vec![2, 4], vec![Null; 3]),
                (vec![8], vec![]),
                (vec![9, 1], vec![Null; 2]),
            ]),
        ]
    );
    let absent = sift_pattern_trees(&Tree::default(), &Tree::default(), 3, &|| false).unwrap();
    assert_eq!(absent.len(), 3);
    assert!(absent.iter().all(|output| output.is_empty()));
}

#[test]
fn invalid_inputs_and_output_budget_are_atomic_nodes_policy() {
    let items = [n(1.), n(2.)];
    for pattern in [
        vec![],
        numbers(&[-1.]),
        numbers(&[2.]),
        numbers(&[0.5]),
        numbers(&[f64::NAN]),
        numbers(&[f64::INFINITY]),
        vec![Value::Point([0.; 3])],
    ] {
        assert!(sift_pattern_branch(&items, &pattern, 2, &|| false).is_err());
    }
    assert!(sift_pattern_branch(&[Missing], &numbers(&[0.]), 2, &|| false).is_err());
    for count in [0, MAX_OUTPUT_COUNT + 1] {
        assert!(sift_pattern_branch(&items, &numbers(&[0.]), count, &|| false).is_err());
    }
    let large = vec![n(1.); MAX_ITEMS];
    assert!(sift_pattern_branch(&large, &numbers(&[0.]), MAX_OUTPUT_COUNT, &|| false).is_err());
    assert!(sift_pattern_branch(&items, &numbers(&[0.]), 2, &|| true).is_err());
    assert_eq!(
        sift_pattern_branch(&[], &[], 3, &|| false).unwrap(),
        [vec![], vec![], vec![]]
    );
}

#[test]
fn legacy_selector_remains_compact_until_native_null_is_available() {
    let items = numbers(&[1., 2., 3., 4.]);
    let pattern = numbers(&[0., 1.]);
    let output = numbers(&[1.]);
    assert_eq!(
        nodes::gh_sets::run_list(NodeKind::SetSift, &[&items, &pattern, &output], &|| false),
        Ok(numbers(&[2., 4.]))
    );
}
