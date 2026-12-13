//! Literal Simplify fixtures derived from published GH1 semantics.
//! These are not captures from a running Grasshopper installation.
//! GH1 UI singleton paths differ from the documented DataTree<T> SDK policy;
//! NODES intentionally implements the latter (docs/DATA_TREE_ENGINE.md).
//! Mixed-depth nonleading overlap is independently owned by Draft PR #1206.
//! Sources:
//! https://developer.rhino3d.com/api/grasshopper/html/M_Grasshopper_DataTree_1_SimplifyPaths.htm
//! https://discourse.mcneel.com/t/simplify-a-tree-which-contains-a-single-item-component-not-working/61895

use nodes::data_tree::{self, PortTransform};
use nodes::data_tree_nodes::run_tree;
use nodes::model::{Graph, NodeKind, Tree, Value};

fn tree(entries: &[(&[u32], &[f64])]) -> Tree {
    Tree {
        branches: entries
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

fn assert_simplify(input: Tree, expected: Tree) {
    let before = input.clone();
    let actual = data_tree::simplify(&input).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(
        actual.branches.keys().collect::<Vec<_>>(),
        expected.branches.keys().collect::<Vec<_>>()
    );
    assert_eq!(actual.item_count(), before.item_count());
    assert_eq!(actual.branches.len(), before.branches.len());
    assert_eq!(data_tree::simplify(&actual).unwrap(), expected);
    assert_eq!(
        data_tree::apply_transform(&input, PortTransform::Simplify).unwrap(),
        expected
    );
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::SimplifyTree, [0., 0.]).unwrap();
    assert_eq!(
        run_tree(
            graph.node(id).unwrap(),
            std::slice::from_ref(&input),
            &|| false,
        )
        .unwrap(),
        expected
    );
    assert_eq!(input, before);
}

#[test]
fn simplify_equal_depth_removes_disjoint_shared_columns_without_reordering_items() {
    // Shared columns are 0, 2 and 4; indices 2 and 10 sort numerically.
    // Insertion order and repeated/nonmonotonic items must not affect results.
    let input = tree(&[
        (&[9, 10, 7, 2, 6], &[31., -2., 31.]),
        (&[9, 2, 7, 10, 6], &[20., 10.]),
        (&[9, 2, 7, 2, 6], &[4., 1., 4.]),
    ]);
    let expected = tree(&[
        (&[2, 2], &[4., 1., 4.]),
        (&[2, 10], &[20., 10.]),
        (&[10, 2], &[31., -2., 31.]),
    ]);
    assert_simplify(input, expected);
}

#[test]
fn simplify_mixed_depth_only_compares_columns_present_in_every_path() {
    // The 9 shared by both longer paths is absent from the shortest path.
    // It must survive even though both longer paths contain it.
    let input = tree(&[
        (&[8, 10, 9, 3], &[50., 40.]),
        (&[8, 2], &[7., 6., 7.]),
        (&[8, 10, 9], &[30.]),
    ]);
    let expected = tree(&[
        (&[2], &[7., 6., 7.]),
        (&[10, 9], &[30.]),
        (&[10, 9, 3], &[50., 40.]),
    ]);
    assert_simplify(input, expected);
}

#[test]
fn simplify_mixed_depth_with_no_shared_columns_keeps_paths_and_items() {
    let input = tree(&[
        (&[10, 3, 8], &[5., 1., 5.]),
        (&[2], &[4., 3.]),
        (&[10, 9], &[]),
    ]);
    assert_simplify(input.clone(), input);
}

#[test]
fn simplify_single_branch_uses_sdk_last_index_even_when_it_is_zero() {
    assert_simplify(
        tree(&[(&[8, 3, 0], &[6., 2., 6.])]),
        tree(&[(&[0], &[6., 2., 6.])]),
    );
    // Already minimal, nonzero path: don't renumber to zero.
    let input = tree(&[(&[17], &[9., 3.])]);
    assert_simplify(input.clone(), input);
}

#[test]
fn simplify_shared_shortest_prefix_keeps_only_the_shortest_final_index() {
    // The shortest path cannot become empty, but longer paths must still lose
    // the shared prefix. {5} stays {5}; {5;6} becomes {6}.
    assert_simplify(
        tree(&[(&[5], &[1.]), (&[5, 6], &[2.])]),
        tree(&[(&[5], &[1.]), (&[6], &[2.])]),
    );
    // The same rule applies when several invariant columns are shared.
    assert_simplify(
        tree(&[(&[5, 7], &[1.]), (&[5, 7, 9], &[2.])]),
        tree(&[(&[7], &[1.]), (&[9], &[2.])]),
    );
}
