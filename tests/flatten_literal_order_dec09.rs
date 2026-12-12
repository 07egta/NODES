//! Literal regression fixtures for the existing borrowed Flatten API.
//!
//! GH1: each branch is appended sequentially in path order:
//! https://developer.rhino3d.com/en/guides/grasshopper/gh-algorithms-and-data-structures/advanced-data-structures/
//! Default destination {0}:
//! https://developer.rhino3d.com/api/grasshopper/html/M_Grasshopper_DataTree_1_Flatten.htm
//! Mixed-depth paths are representable but unusual in ordinary GH logic:
//! https://developer.rhino3d.com/en/guides/rhinopython/grasshopper-datatrees-and-python/
//!
//! Expected items are fixed literals, never derived from the input BTreeMap's
//! traversal or another transform. Numeric lexicographic order (prefix first)
//! and all-empty topology are pinned as NODES contracts; the GH1 documentation
//! does not fully specify those edge cases, and no GH runtime capture is claimed.
//! Independent of the unmerged custom-destination and owned Flatten APIs.

use nodes::data_tree::{PortTransform, apply_transform, flatten};
use nodes::model::{Tree, Value};
use std::collections::BTreeMap;

fn numbers(items: &[f64]) -> Vec<Value> {
    items.iter().copied().map(Value::Number).collect()
}

fn tree(entries: &[(&[u32], &[f64])]) -> Tree {
    Tree {
        branches: entries
            .iter()
            .map(|(path, items)| (path.to_vec(), numbers(items)))
            .collect(),
    }
}

fn assert_flat(input: &Tree, expected_items: &[f64]) -> Result<(), String> {
    let before = input.clone();
    let expected = Tree {
        branches: BTreeMap::from([(vec![0], numbers(expected_items))]),
    };

    let actual = flatten(input)?;
    assert_eq!(actual, expected, "borrowed Flatten");
    assert_eq!(
        apply_transform(input, PortTransform::Flatten)?,
        expected,
        "Flatten input-port adapter"
    );
    assert_eq!(*input, before, "Flatten must not mutate its source");
    assert_eq!(flatten(&actual)?, expected, "Flatten is idempotent");
    Ok(())
}

#[test]
fn mixed_depth_numeric_path_order_and_ragged_branches() -> Result<(), String> {
    // Intentionally unsorted insertion, numeric 2 vs 10, prefix-related paths,
    // leading/interleaved/trailing empty branches, duplicates and unsorted items.
    let entries: [(&[u32], &[f64]); 11] = [
        (&[10], &[-10., 2.]),
        (&[2, 10], &[20., 3., 20.]),
        (&[2], &[9.]),
        (&[0], &[]),
        (&[2, 2, 1], &[8., -3.]),
        (&[2, 2], &[]),
        (&[1, 9], &[4., 4.]),
        (&[10, 1], &[]),
        (&[11], &[]),
        (&[2, 1], &[1.]),
        (&[2, 2, 0], &[6.]),
    ];
    let expected = [4., 4., 9., 1., 6., 8., -3., 20., 3., 20., -10., 2.];

    assert_flat(&tree(&entries), &expected)?;
    let mut permuted = entries;
    permuted.reverse();
    assert_flat(&tree(&permuted), &expected)?;
    permuted.rotate_left(4);
    assert_flat(&tree(&permuted), &expected)
}

#[test]
fn existing_zero_branch_and_descendants_are_not_overwritten() -> Result<(), String> {
    let input = tree(&[
        (&[0, 10], &[5., 1.]),
        (&[1], &[3.]),
        (&[0], &[7., 7.]),
        (&[0, 2], &[]),
        (&[0, 2, 8], &[9.]),
    ]);
    assert_flat(&input, &[7., 7., 9., 5., 1., 3.])
}

#[test]
fn single_nonzero_path_becomes_zero_without_reordering_items() -> Result<(), String> {
    let input = tree(&[(&[4, 9, 2], &[3., -1., 3., 0.])]);
    assert_flat(&input, &[3., -1., 3., 0.])
}

#[test]
fn empty_topology_is_the_existing_nodes_single_empty_zero_path() -> Result<(), String> {
    // Empty input vs existing empty branches are intentionally distinct fixtures.
    // GH1 runtime parity for these two inputs remains unverified.
    let absent = Tree::default();
    let one_empty = tree(&[(&[9, 8], &[])]);
    let all_empty = tree(&[(&[10], &[]), (&[0, 1], &[]), (&[0], &[])]);
    assert_flat(&absent, &[])?;
    assert_flat(&one_empty, &[])?;
    assert_flat(&all_empty, &[])
}
