//! Contract fixtures for the interaction between Clean Tree and Prune Tree.
//!
//! These expectations are derived from public GH1 component references, not
//! captured Rhino/Grasshopper runtime output. See the accompanying contract
//! note for the deliberately unsupported Null/invalid-item boundary.

use nodes::data_tree::Slot;
use nodes::data_tree_nodes;
use nodes::gh_sets;
use nodes::model::{Graph, NodeKind, Tree, Value};

fn cleanup_fixture() -> Tree {
    Tree {
        branches: [
            (vec![0], vec![]),
            (vec![2], vec![Value::Number(0.)]),
            (
                vec![5, 1],
                vec![Value::Number(10.), Value::Number(11.)],
            ),
            (vec![9], vec![]),
        ]
        .into(),
    }
}

fn clean(tree: Tree, remove_empty: f64) -> Result<Tree, String> {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::TreeClean, [0., 0.])?;
    let node = graph.node(id).ok_or("missing Clean Tree node")?;
    gh_sets::run_tree(
        node,
        &[tree, Tree::single(Value::Number(remove_empty))],
        &|| false,
    )
}

fn prune(tree: Tree, min: f64, max: f64) -> Result<Tree, String> {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::PruneTree, [0., 0.])?;
    let node = graph.node(id).ok_or("missing Prune Tree node")?;
    data_tree_nodes::run_tree(
        node,
        &[
            tree,
            Tree::single(Value::Number(min)),
            Tree::single(Value::Number(max)),
        ],
        &|| false,
    )
}

#[test]
fn missing_null_and_valid_zero_have_distinct_slot_tags() {
    // Slot is a generic presence contract; it does not add Value::Null to the
    // current graph model or claim that a Null item can be evaluated today.
    let missing = Slot::<Value>::Missing;
    let null = Slot::<Value>::Null;
    let zero = Slot::Item(Value::Number(0.));

    assert_ne!(missing, null);
    assert_ne!(missing, zero);
    assert_ne!(null, zero);
}

#[test]
fn prune_zero_minimum_keeps_explicit_empty_branches_until_cleaned() -> Result<(), String> {
    let input = cleanup_fixture();

    // Inclusive maximum=1 retains both explicit empty branches (count 0) and
    // the single valid zero item (count 1); the two-item branch is excluded.
    // Sparse paths absent from the input are not materialized.
    let bounded = prune(input.clone(), 0., 1.)?;
    let expected_bounded = Tree {
        branches: [
            (vec![0], vec![]),
            (vec![2], vec![Value::Number(0.)]),
            (vec![9], vec![]),
        ]
        .into(),
    };
    assert_eq!(bounded, expected_bounded);

    // Minimum=1 intentionally excludes the empty branches but counts zero as
    // a real item. This is Prune Tree's explicit count policy, not Null cleanup.
    let min_one = prune(input, 1., 1.)?;
    let expected_nonempty = Tree {
        branches: [(vec![2], vec![Value::Number(0.)])].into(),
    };
    assert_eq!(min_one, expected_nonempty);

    // Clean Tree has an independent opt-in for removing present empty branches.
    assert_eq!(clean(bounded.clone(), 0.)?, bounded);
    assert_eq!(clean(bounded, 1.)?, expected_nonempty);
    let branchless = Tree::default();
    let one_empty_branch = Tree {
        branches: [(vec![4], vec![])].into(),
    };
    assert_ne!(branchless, one_empty_branch);
    assert_eq!(prune(one_empty_branch.clone(), 0., 0.)?, one_empty_branch);
    assert_eq!(prune(one_empty_branch.clone(), 1., 0.)?, branchless);
    assert_eq!(clean(one_empty_branch.clone(), 0.)?, one_empty_branch);
    assert_eq!(clean(one_empty_branch, 1.)?, branchless);
    assert_eq!(prune(branchless.clone(), 0., 0.)?, branchless);
    Ok(())
}
