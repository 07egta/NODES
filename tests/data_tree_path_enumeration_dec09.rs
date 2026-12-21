//! Regression fixture for the current public path-enumeration API.
//!
//! McNeel documents a sorted collection of integer paths, including sparse
//! and mixed-depth paths:
//! https://developer.rhino3d.com/guides/rhinopython/grasshopper-datatrees-and-python/
//! https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.data.gh-path/
//! The separate PathLengthComparer prefers shorter paths:
//! https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.data.gh-path.pathlengthcomparer/
//!
//! The exact mixed-depth comparator is not specified by those pages. These
//! literal expectations pin NODES' numeric lexicographic (prefix-first)
//! contract, as documented in docs/DATA_TREE_ENGINE.md; they are not a
//! recorded Grasshopper runtime oracle. No transform or evaluator is tested.

use nodes::data_tree::{path_text, statistics, validate_topology};
use nodes::model::{Tree, Value};

fn assert_order(entries: &[(&[u32], usize)], expected: &[(&[u32], usize)]) {
    let want: Vec<_> = expected
        .iter()
        .map(|(path, count)| (path.to_vec(), *count))
        .collect();

    // Exercise insertion in both directions and a rotated order. Expectations
    // are never sorted or derived from the tree under test.
    let mut order = entries.to_vec();
    for permutation in 0..3 {
        if permutation == 1 {
            order.reverse();
        } else if permutation == 2 {
            let shift = order.len() / 2;
            order.rotate_left(shift);
        }
        let tree = Tree {
            branches: order
                .iter()
                .map(|(path, count)| (path.to_vec(), vec![Value::Number(1.); *count]))
                .collect(),
        };
        validate_topology(&tree).unwrap();
        let before = tree.clone();
        assert_eq!(statistics(&tree), want, "permutation {permutation}");
        assert_eq!(tree, before);
    }
}

#[test]
fn multi_digit_indices_are_numeric_at_each_level() {
    let input: [(&[u32], usize); 8] = [
        (&[100], 1),
        (&[2, 100], 2),
        (&[2, 10], 3),
        (&[10], 4),
        (&[2, 9], 0),
        (&[9], 5),
        (&[2, 2], 6),
        (&[1], 7),
    ];
    let expected: [(&[u32], usize); 8] = [
        (&[1], 7),
        (&[2, 2], 6),
        (&[2, 9], 0),
        (&[2, 10], 3),
        (&[2, 100], 2),
        (&[9], 5),
        (&[10], 4),
        (&[100], 1),
    ];
    assert_order(&input, &expected);
}

#[test]
fn mixed_depth_prefixes_and_empty_branches_have_explicit_ordinals() {
    // All branches are empty: a Flatten-only test cannot distinguish their
    // order, or even detect a lost empty path in the source enumeration.
    let input: [(&[u32], usize); 12] = [
        (&[10], 0),
        (&[2, 10], 0),
        (&[2, 2, 0], 0),
        (&[2], 0),
        (&[2, 2], 0),
        (&[0, 100, 1], 0),
        (&[1], 0),
        (&[0], 0),
        (&[2, 0], 0),
        (&[2, 2, 10], 0),
        (&[2, 2, 2], 0),
        (&[0, 100], 0),
    ];
    let expected: [(&[u32], usize); 12] = [
        (&[0], 0),
        (&[0, 100], 0),
        (&[0, 100, 1], 0),
        (&[1], 0),
        (&[2], 0),
        (&[2, 0], 0),
        (&[2, 2], 0),
        (&[2, 2, 0], 0),
        (&[2, 2, 2], 0),
        (&[2, 2, 10], 0),
        (&[2, 10], 0),
        (&[10], 0),
    ];
    assert_order(&input, &expected);
    assert!(statistics(&Tree::default()).is_empty());
}

#[test]
fn high_valid_indices_keep_numeric_order_and_decimal_labels() {
    let input: [(&[u32], usize); 6] = [
        (&[2147483647, 0], 1),
        (&[2147483646, 10], 2),
        (&[2147483647], 0),
        (&[2147483646, 2], 3),
        (&[2147483646], 4),
        (&[999], 5),
    ];
    let expected: [(&[u32], usize); 6] = [
        (&[999], 5),
        (&[2147483646], 4),
        (&[2147483646, 2], 3),
        (&[2147483646, 10], 2),
        (&[2147483647], 0),
        (&[2147483647, 0], 1),
    ];
    assert_order(&input, &expected);
    assert_eq!(path_text(&[2147483646, 10]), "{2147483646;10}");
    assert_eq!(path_text(&[2147483647, 0]), "{2147483647;0}");
}
