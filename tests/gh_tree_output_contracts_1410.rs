use nodes::gh_tree_outputs::{create_set_outputs, explode_tree_outputs, tree_statistics_outputs};
use nodes::model::{Tree, Value};

fn input() -> Tree {
    Tree {
        branches: [
            (
                vec![2, 7],
                vec![Value::Number(4.), Value::Number(2.), Value::Number(4.)],
            ),
            (vec![5], vec![]),
            (
                vec![9, 1],
                vec![
                    Value::Point([1., 2., 3.]),
                    Value::Number(1.),
                    Value::Point([1., 2., 3.]),
                ],
            ),
        ]
        .into(),
    }
}

#[test]
fn create_set_map_is_local_to_each_sparse_branch_and_keeps_empty_branches() {
    let tree = input();
    let [set, map] = create_set_outputs(&tree, &|| false).unwrap();
    assert_eq!(
        set.branches,
        [
            (vec![2, 7], vec![Value::Number(4.), Value::Number(2.)]),
            (vec![5], vec![]),
            (
                vec![9, 1],
                vec![Value::Point([1., 2., 3.]), Value::Number(1.)],
            ),
        ]
        .into()
    );
    assert_eq!(
        map.branches,
        [
            (
                vec![2, 7],
                vec![Value::Number(0.), Value::Number(1.), Value::Number(0.)],
            ),
            (vec![5], vec![]),
            (
                vec![9, 1],
                vec![Value::Number(0.), Value::Number(1.), Value::Number(0.)],
            ),
        ]
        .into()
    );
}

#[test]
fn tree_statistics_and_explode_agree_in_order_but_not_in_type() {
    let tree = input();
    let stats = tree_statistics_outputs(&tree, &|| false).unwrap();
    assert_eq!(stats.paths, vec![vec![2, 7], vec![5], vec![9, 1]]);
    assert_eq!(stats.lengths, vec![3, 0, 3]);
    assert_eq!(stats.branch_count, 3);
    assert_eq!(stats.item_count, 6);
    let exploded = explode_tree_outputs(&tree, &|| false).unwrap();
    assert_eq!(exploded.len(), 3);
    assert_eq!(exploded[0].ordinal, 0);
    assert_eq!(exploded[0].path, &[2, 7]);
    assert_eq!(
        exploded[0].items,
        &[Value::Number(4.), Value::Number(2.), Value::Number(4.)]
    );
    assert_eq!(exploded[1].ordinal, 1);
    assert_eq!(exploded[1].path, &[5]);
    assert!(exploded[1].items.is_empty());
    assert_eq!(exploded[2].ordinal, 2);
    assert_eq!(exploded[2].path, &[9, 1]);
    assert_eq!(exploded[2].items[1], Value::Number(1.));
}

#[test]
fn absence_empty_and_invalid_topology_are_distinct() {
    let absent = Tree::default();
    let [set, map] = create_set_outputs(&absent, &|| false).unwrap();
    assert!(set.branches.is_empty() && map.branches.is_empty());
    assert!(explode_tree_outputs(&absent, &|| false).unwrap().is_empty());
    let absent_stats = tree_statistics_outputs(&absent, &|| false).unwrap();
    assert_eq!(absent_stats.branch_count, 0);
    assert_eq!(absent_stats.item_count, 0);
    assert!(absent_stats.paths.is_empty());
    assert!(absent_stats.lengths.is_empty());

    let empty = Tree {
        branches: [(vec![4], vec![])].into(),
    };
    let empty_stats = tree_statistics_outputs(&empty, &|| false).unwrap();
    assert_eq!(empty_stats.branch_count, 1);
    assert_eq!(empty_stats.item_count, 0);
    assert_eq!(empty_stats.paths, vec![vec![4]]);
    assert_eq!(empty_stats.lengths, vec![0]);
    assert_eq!(explode_tree_outputs(&empty, &|| false).unwrap().len(), 1);
    let invalid = Tree {
        branches: [(vec![], vec![])].into(),
    };
    assert!(create_set_outputs(&invalid, &|| false).is_err());
    assert!(explode_tree_outputs(&invalid, &|| false).is_err());
    assert!(tree_statistics_outputs(&invalid, &|| false).is_err());
}

#[test]
fn tree_statistics_handles_maximum_sparse_mixed_depth_tree_without_mutation() {
    use nodes::model::MAX_ITEMS;

    let deep_path = std::iter::once(i32::MAX as u32)
        .chain((0..31).map(|i| i as u32))
        .collect::<Vec<_>>();
    let mut branches = std::collections::BTreeMap::new();
    let mut expected_item_count = 0usize;

    for i in 0..MAX_ITEMS {
        let index = u32::try_from(i).unwrap();
        let path = if i + 1 == MAX_ITEMS {
            deep_path.clone()
        } else {
            let first = index * 131_071;
            let second = index * 97 + 3;
            match i % 3 {
                0 => vec![first],
                1 => vec![first, second],
                _ => vec![first, second, (i % 251) as u32],
            }
        };
        let items = match i % 10 {
            0 | 1 => vec![],
            2 => vec![
                Value::Number(i as f64),
                Value::Point([i as f64, 1.0, -1.0]),
            ],
            _ => vec![Value::Number(i as f64)],
        };
        expected_item_count += items.len();
        branches.insert(path, items);
    }

    let tree = Tree { branches };
    let before = tree.clone();
    let stats = tree_statistics_outputs(&tree, &|| false).unwrap();
    let expected_paths = tree.branches.keys().cloned().collect::<Vec<_>>();
    let expected_lengths = tree.branches.values().map(Vec::len).collect::<Vec<_>>();

    assert_eq!(stats.branch_count, MAX_ITEMS);
    assert_eq!(stats.item_count, expected_item_count);
    assert_eq!(stats.paths, expected_paths);
    assert_eq!(stats.lengths, expected_lengths);
    assert_eq!(stats.lengths.iter().sum::<usize>(), expected_item_count);
    assert!(stats.paths.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(stats.paths.last(), Some(&deep_path));
    assert_eq!(deep_path.len(), 32);
    assert_eq!(deep_path[0], i32::MAX as u32);
    assert!(stats.lengths.contains(&0));
    assert_eq!(tree, before);
}

#[test]
fn tree_statistics_cancels_during_branch_scan_without_mutating_source() {
    use std::cell::Cell;

    let tree = Tree {
        branches: (0..64)
            .map(|i| (vec![i * 2], vec![Value::Number(i as f64)]))
            .collect(),
    };
    let before = tree.clone();
    let checks = Cell::new(0usize);
    let stop = || {
        let next = checks.get() + 1;
        checks.set(next);
        next == 5
    };

    assert!(tree_statistics_outputs(&tree, &stop).is_err());
    assert_eq!(checks.get(), 5);
    assert_eq!(tree, before);
}

#[test]
fn tree_statistics_rejects_path_depth_and_index_outside_topology_contract() {
    let too_deep = Tree {
        branches: [(vec![0; 33], vec![])].into(),
    };
    let too_large = Tree {
        branches: [(vec![i32::MAX as u32 + 1], vec![])].into(),
    };

    assert!(tree_statistics_outputs(&too_deep, &|| false).is_err());
    assert!(tree_statistics_outputs(&too_large, &|| false).is_err());
}

#[test]
fn cancellation_and_nonfinite_values_fail_without_partial_results() {
    let tree = input();
    assert!(create_set_outputs(&tree, &|| true).is_err());
    assert!(tree_statistics_outputs(&tree, &|| true).is_err());
    assert!(explode_tree_outputs(&tree, &|| true).is_err());
    let invalid = Tree::single(Value::Number(f64::NAN));
    assert!(create_set_outputs(&invalid, &|| false).is_err());
}
