//! Explicit zero-item topology across existing whole-tree operations.
//! GH1 SDK: DataTree<T>.BranchCount, DataCount, EnsurePath, PathExists,
//! MergeTree and GH_Structure<T>.IsEmpty distinguish topology from payload.
//! https://developer.rhino3d.com/api/gh1/type/grasshopper.datatree-1/
//! The zero-width Flip Matrix and Unflatten edge cases below pin NODES
//! behavior, not an executable Grasshopper oracle.

use nodes::data_tree as dt;
use nodes::data_tree_nodes::run_tree;
use nodes::model::{Graph, NodeKind, Tree, Value};

fn tree(branches: &[(&[u32], &[f64])]) -> Tree {
    Tree {
        branches: branches
            .iter()
            .map(|(path, values)| {
                (
                    path.to_vec(),
                    values.iter().copied().map(Value::Number).collect(),
                )
            })
            .collect(),
    }
}

fn run(kind: NodeKind, inputs: &[Tree]) -> Result<Tree, String> {
    let mut graph = Graph::default();
    let id = graph.add(kind, [0., 0.])?;
    run_tree(graph.node(id).unwrap(), inputs, &|| false)
}

#[test]
fn merge_preserves_unique_empty_paths_and_coalesces_shared_paths() {
    let left = tree(&[
        (&[2, 1], &[]),
        (&[2, 3], &[0., 11.]),
        (&[2, 7], &[]),
        (&[4], &[]),
    ]);
    let right = tree(&[
        (&[2, 1], &[]),
        (&[2, 3], &[22.]),
        (&[2, 5], &[]),
        (&[2, 7], &[70.]),
        (&[4], &[]),
    ]);
    let expected = tree(&[
        (&[2, 1], &[]),
        (&[2, 3], &[0., 11., 22.]),
        (&[2, 5], &[]),
        (&[2, 7], &[70.]),
        (&[4], &[]),
    ]);
    let merged = run(NodeKind::MergeTree, &[left.clone(), right.clone()]).unwrap();
    assert_eq!(merged, expected);
    assert_eq!(dt::merge(&[left, right]).unwrap(), expected);
    assert_eq!(dt::branch(&merged, &[2, 1]), Some(&[][..]));
    assert_eq!(dt::branch(&merged, &[2, 5]), Some(&[][..]));
    assert_eq!(dt::branch(&merged, &[2, 6]), None);
    assert_eq!(dt::item(&merged, &[2, 1], 0), None);
    assert_eq!(dt::item(&merged, &[2, 3], 0), Some(&Value::Number(0.)));
    assert_eq!(merged.item_count(), 4);
    assert_eq!(merged.branches.len(), 5);
}

#[test]
fn zero_item_merge_retains_topology_for_zero_width_flip() {
    let empty = Tree::default();
    let left = tree(&[(&[7, 2], &[])]);
    let right = tree(&[(&[7, 2], &[]), (&[7, 9], &[])]);
    let expected = tree(&[(&[7, 2], &[]), (&[7, 9], &[])]);

    assert_eq!(empty.item_count(), expected.item_count());
    assert_ne!(empty, expected);
    assert_eq!(
        run(NodeKind::MergeTree, &[empty.clone(), left.clone()]).unwrap(),
        left
    );
    assert_eq!(
        run(NodeKind::MergeTree, &[empty.clone(), empty.clone()]).unwrap(),
        empty
    );
    let merged = run(NodeKind::MergeTree, &[left, right]).unwrap();
    assert_eq!(merged, expected);
    // A rectangular zero-width matrix preserves its explicit NODES paths.
    assert_eq!(
        run(NodeKind::FlipMatrix, std::slice::from_ref(&merged)).unwrap(),
        expected
    );
    assert_eq!(
        dt::statistics(&merged),
        vec![(vec![7, 2], 0), (vec![7, 9], 0)]
    );
    assert_eq!(dt::branch(&merged, &[7, 3]), None);
}

#[test]
fn zero_item_unflatten_uses_guide_topology_not_source_topology() {
    let empty = Tree::default();
    let source = tree(&[(&[3], &[]), (&[5, 2], &[])]);
    let guide = tree(&[(&[8, 1], &[]), (&[8, 6], &[]), (&[8, 9], &[])]);
    for input in [&empty, &source] {
        let restored = run(NodeKind::UnflattenTree, &[input.clone(), guide.clone()]).unwrap();
        assert_eq!(restored, guide);
        assert_eq!(restored.item_count(), 0);
        assert_eq!(restored.branches.len(), 3);
        assert_eq!(dt::branch(&restored, &[8, 6]), Some(&[][..]));
        assert_eq!(dt::branch(&restored, &[3]), None);
        assert_eq!(
            run(NodeKind::UnflattenTree, &[input.clone(), empty.clone()]).unwrap(),
            empty
        );
    }
    // Zero is an actual item, so a one-item source cannot use a zero-item guide.
    let zero = Tree::single(Value::Number(0.));
    assert!(run(NodeKind::UnflattenTree, &[zero, guide]).is_err());
}
