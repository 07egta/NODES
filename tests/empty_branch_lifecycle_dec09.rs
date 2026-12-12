//! Empty-branch lifecycle fixtures, independent of the evaluator and tree representation changes.
//!
//! GH1 SDK contracts (public documentation, not observed Rhino runtime):
//! - https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.data.igh-structure/
//!   IsEmpty means no paths/branches, not merely zero data items.
//! - https://developer.rhino3d.com/api/gh1/type/grasshopper.datatree-1/
//!   EnsurePath, PathExists, ItemExists, ClearData and MergeTree distinguish
//!   defined branches from data items; ClearData retains paths.
//! - https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.data.gh-graftmode/
//!   GraftEmptyLists/GraftAll opt into empty lists. NODES always retains them.
//! - https://developer.rhino3d.com/api/grasshopper/html/M_Grasshopper_DataTree_1_Flatten.htm
//!   Flatten's default target is {0}; the no-path edge needs a GH1 runtime oracle.
//!
//! Tests of exact NODES output (Entwine, Trim, zero-width Flip Matrix,
//! zero-item Flatten/Unflatten, native saved graphs and Tree Statistics) are
//! intentional native contracts, not claims of exact GH1 component parity.
//! Existing Graft, Simplify, Clean/Prune, and multi-selector PRs own their
//! individual implementations. This file checks cross-operation lifecycle only.

use nodes::data_tree as dt;
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::persistence::{Project, decode_project};

fn numbers(branches: &[(&[u32], &[f64])]) -> Tree {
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

#[test]
fn zero_items_do_not_imply_zero_paths() {
    let absent = Tree::default();
    let defined = numbers(&[(&[4, 7], &[]), (&[9], &[])]);
    let zero = numbers(&[(&[4, 7], &[0.]), (&[9], &[])]);
    assert_eq!(absent.item_count(), 0);
    assert_eq!(defined.item_count(), 0);
    assert_eq!(defined.branches.len(), 2);
    assert_ne!(absent, defined);
    assert_eq!(absent.weight(), 0);
    assert_eq!(defined.weight(), 5);
    assert_eq!(dt::branch(&absent, &[4, 7]), None);
    assert_eq!(dt::branch(&defined, &[4, 7]), Some(&[][..]));
    assert_eq!(dt::branch(&defined, &[4]), None);
    assert_eq!(dt::item(&defined, &[4, 7], 0), None);
    assert_eq!(dt::item(&absent, &[4, 7], 0), None);
    assert_eq!(dt::item(&zero, &[4, 7], 0), Some(&Value::Number(0.)));
    assert_eq!(dt::statistics(&absent), vec![]);
    assert_eq!(
        dt::statistics(&defined),
        vec![(vec![4, 7], 0), (vec![9], 0)]
    );
    dt::validate_topology(&defined).unwrap();
}

#[test]
fn merge_then_reverse_retains_unique_empty_paths_without_inserting_items() {
    let a = numbers(&[(&[1, 2], &[]), (&[3], &[10., 20.]), (&[8], &[])]);
    let b = numbers(&[(&[1, 2], &[0.]), (&[3], &[]), (&[6], &[])]);
    let merged = dt::merge(&[Tree::default(), a.clone(), b.clone()]).unwrap();
    assert_eq!(
        merged,
        numbers(&[
            (&[1, 2], &[0.]),
            (&[3], &[10., 20.]),
            (&[6], &[]),
            (&[8], &[])
        ])
    );
    let reversed = dt::reverse(&merged).unwrap();
    assert_eq!(
        reversed,
        numbers(&[
            (&[1, 2], &[0.]),
            (&[3], &[20., 10.]),
            (&[6], &[]),
            (&[8], &[])
        ])
    );
    assert_eq!(dt::branch(&a, &[1, 2]), Some(&[][..]));
    assert_eq!(dt::branch(&b, &[3]), Some(&[][..]));
    assert_eq!(dt::item(&reversed, &[6], 0), None);
    assert_eq!(dt::branch(&reversed, &[7]), None);
}

#[test]
fn entwine_trim_and_explicit_prune_do_not_confuse_empty_paths_with_missing_inputs() {
    let a = numbers(&[(&[7, 2], &[]), (&[7, 3], &[0.]), (&[8, 9], &[])]);
    let b = numbers(&[(&[7, 2], &[])]);
    let prefixed = dt::entwine(&[a, Tree::default(), b]).unwrap();
    assert_eq!(
        prefixed,
        numbers(&[
            (&[0, 7, 2], &[]),
            (&[0, 7, 3], &[0.]),
            (&[0, 8, 9], &[]),
            (&[2, 7, 2], &[]),
        ])
    );
    let trimmed = dt::trim(&prefixed, 1).unwrap();
    assert_eq!(
        trimmed,
        numbers(&[(&[0, 7], &[0.]), (&[0, 8], &[]), (&[2, 7], &[])])
    );
    assert_eq!(dt::branch(&trimmed, &[1, 7]), None);
    assert_eq!(dt::branch(&trimmed, &[2, 7]), Some(&[][..]));
    let pruned = dt::prune_empty(&trimmed).unwrap();
    assert_eq!(pruned, numbers(&[(&[0, 7], &[0.])]));
    assert_eq!(dt::branch(&pruned, &[2, 7]), None);
    assert_eq!(dt::branch(&trimmed, &[2, 7]), Some(&[][..]));
}

#[test]
fn zero_item_flatten_is_lossy_but_unflatten_uses_guide_topology() {
    let absent = Tree::default();
    let defined = numbers(&[(&[3, 7], &[]), (&[8, 1], &[]), (&[9], &[])]);
    // Current NODES policy: both inputs flatten into a defined {0} empty branch.
    // Do not generalize this no-path edge to the GH1 UI or all SDK versions.
    let flattened_absent = dt::flatten(&absent).unwrap();
    let flattened_defined = dt::flatten(&defined).unwrap();
    let expected = numbers(&[(&[0], &[])]);
    assert_eq!(flattened_absent, expected);
    assert_eq!(flattened_defined, expected);

    for data in [&absent, &flattened_defined] {
        assert_eq!(dt::unflatten(data, &absent).unwrap(), absent);
        assert_eq!(dt::unflatten(data, &defined).unwrap(), defined);
    }
    // The guide is topology, not a source of values.
    let nonempty = numbers(&[(&[0], &[0.])]);
    assert!(dt::unflatten(&nonempty, &defined).is_err());
    assert!(dt::unflatten(&absent, &nonempty).is_err());
}

#[test]
fn flip_matrix_distinguishes_absent_zero_width_and_ragged_rows() {
    let absent = Tree::default();
    let zero_width = numbers(&[(&[5, 2], &[]), (&[5, 8], &[])]);
    assert_eq!(dt::flip_matrix(&absent).unwrap(), absent);
    // NODES explicitly keeps the two defined zero-width rows.
    assert_eq!(dt::flip_matrix(&zero_width).unwrap(), zero_width);
    let ragged = numbers(&[(&[5, 2], &[]), (&[5, 8], &[0.])]);
    assert!(dt::flip_matrix(&ragged).is_err());
    assert_eq!(dt::branch(&ragged, &[5, 2]), Some(&[][..]));
    let without_empty = dt::prune_empty(&ragged).unwrap();
    assert_eq!(
        dt::flip_matrix(&without_empty).unwrap(),
        numbers(&[(&[5, 0], &[0.])])
    );
}

#[test]
fn baked_project_roundtrip_and_statistics_distinguish_zero_paths_from_empty_paths() {
    let cases = [
        (Tree::default(), Tree::default()),
        (
            numbers(&[(&[4, 7], &[]), (&[9], &[])]),
            numbers(&[(&[4, 7], &[0.]), (&[9], &[0.])]),
        ),
        (
            numbers(&[(&[4, 7], &[]), (&[9], &[0., 12.])]),
            numbers(&[(&[4, 7], &[0.]), (&[9], &[2.])]),
        ),
    ];
    for (source_tree, expected_counts) in cases {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let counts = graph.add(NodeKind::TreeStatistics, [200., 0.]).unwrap();
        graph.bake_node(source, &source_tree).unwrap();
        graph.connect(source, counts, "tree").unwrap();
        let before = Evaluator::default().evaluate(&graph, &|| false);
        assert_eq!(before.outputs[&source], Ok(source_tree.clone()));
        assert_eq!(before.outputs[&counts], Ok(expected_counts.clone()));
        let bytes = serde_json::to_vec(&Project::new("empty branch lifecycle", graph)).unwrap();
        let loaded = decode_project(&bytes).unwrap();
        let after = Evaluator::default().evaluate(&loaded.graph, &|| false);
        assert_eq!(after.outputs[&source], Ok(source_tree));
        assert_eq!(after.outputs[&counts], Ok(expected_counts));
    }
}
