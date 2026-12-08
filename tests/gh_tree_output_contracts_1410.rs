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
    assert_eq!(stats.count, 3);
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
    assert_eq!(
        tree_statistics_outputs(&absent, &|| false).unwrap().count,
        0
    );
    let empty = Tree {
        branches: [(vec![4], vec![])].into(),
    };
    assert_eq!(
        tree_statistics_outputs(&empty, &|| false).unwrap().lengths,
        vec![0]
    );
    assert_eq!(explode_tree_outputs(&empty, &|| false).unwrap().len(), 1);
    let invalid = Tree {
        branches: [(vec![], vec![])].into(),
    };
    assert!(create_set_outputs(&invalid, &|| false).is_err());
    assert!(explode_tree_outputs(&invalid, &|| false).is_err());
    assert!(tree_statistics_outputs(&invalid, &|| false).is_err());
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
