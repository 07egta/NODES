//! Graft-only output budget regressions, complementary to #1751 and #1977.
//! GH1 SDK: https://developer.rhino3d.com/api/gh1/type/grasshopper.datatree-1/
//! GH1 modes: https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.data.gh-graftmode/
//! Capacity limits and retaining an explicit empty path are NODES policies,
//! not assertions about Grasshopper's runtime limits.
use nodes::data_tree::{graft, validate_topology};
use nodes::model::{Curve, MAX_ITEMS, MAX_TOTAL_WEIGHT, Tree, Value};
use std::sync::Arc;

fn source_with_empty_path(count: usize, empty_path: Vec<u32>) -> Tree {
    Tree {
        branches: [
            (
                vec![0],
                (0..count).map(|i| Value::Number(i as f64)).collect(),
            ),
            (empty_path, vec![]),
        ]
        .into(),
    }
}

fn assert_numeric_children(output: &Tree, count: usize) {
    assert_eq!(output.item_count(), count);
    for i in 0..count {
        let path = [0, i as u32];
        assert_eq!(
            output.branches.get(path.as_slice()).unwrap().as_slice(),
            &[Value::Number(i as f64)]
        );
    }
}

#[test]
fn graft_counts_retained_empty_paths_in_destination_branch_budget() {
    let input = source_with_empty_path(MAX_ITEMS - 1, vec![1]);
    validate_topology(&input).unwrap();
    let output = graft(&input).unwrap();
    assert_eq!(output.branches.len(), MAX_ITEMS);
    assert_numeric_children(&output, MAX_ITEMS - 1);
    assert_eq!(output.branches.get(&[1][..]).unwrap().len(), 0);

    // Both source limits are respected, but the output would have one
    // additional, distinct empty path beyond the maximum branch count.
    let overflow = source_with_empty_path(MAX_ITEMS, vec![1]);
    validate_topology(&overflow).unwrap();
    assert_eq!(overflow.branches.len(), 2);
    assert_eq!(overflow.item_count(), MAX_ITEMS);
    let before = overflow.clone();
    assert!(graft(&overflow).is_err());
    assert_eq!(overflow, before);
}

#[test]
fn graft_empty_child_collision_at_branch_budget_is_not_an_extra_branch() {
    let child = vec![0, (MAX_ITEMS - 1) as u32];
    let input = source_with_empty_path(MAX_ITEMS, child.clone());
    validate_topology(&input).unwrap();
    let output = graft(&input).unwrap();
    assert_eq!(output.branches.len(), MAX_ITEMS);
    assert_numeric_children(&output, MAX_ITEMS);
    assert_eq!(input.branches[&child].len(), 0);
}

fn curve_with_weight(weight: usize) -> Value {
    Value::Curve(Arc::new(Curve {
        points: (0..weight).map(|i| [i as f64, 0., 0.]).collect(),
        ..Curve::default()
    }))
}

#[test]
fn graft_accounts_for_expanded_path_weight_at_exact_budget() {
    // One length-one source path costs 2 units; every length-two child
    // costs 3. Curve payload weights are the number of cached points.
    let count = 100;
    let budget = MAX_TOTAL_WEIGHT / 2;
    let common_weight = budget / count - 3;
    let tail_weight = common_weight + budget % count;
    let mut items = vec![curve_with_weight(common_weight); count - 1];
    items.push(curve_with_weight(tail_weight));
    let mut input = Tree {
        branches: [(vec![0], items)].into(),
    };
    assert_eq!(input.weight(), budget - 3 * count + 2);
    validate_topology(&input).unwrap();

    let output = graft(&input).unwrap();
    assert_eq!(output.weight(), budget);
    assert_eq!(output.branches.len(), count);
    assert_eq!(output.item_count(), count);
    for (i, value) in input.branches[&vec![0]].iter().enumerate() {
        let path = [0, i as u32];
        assert_eq!(
            output.branches.get(path.as_slice()).unwrap().as_slice(),
            std::slice::from_ref(value)
        );
    }

    // Adding one unit to a payload keeps the source valid, but the extra
    // path overhead would take the destination one unit over its budget.
    input.branches.get_mut(&[0][..]).unwrap()[count - 1] =
        curve_with_weight(tail_weight + 1);
    assert_eq!(input.weight(), budget - 3 * count + 3);
    validate_topology(&input).unwrap();
    let before = input.clone();
    assert!(graft(&input).is_err());
    assert_eq!(input, before);
}
