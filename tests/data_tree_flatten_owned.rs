//! Regression checks for ownership-aware Flatten. These expectations are
//! independent of the implementation, and retain the current NODES contract.
//! GH1 SDK: https://developer.rhino3d.com/api/grasshopper/html/M_Grasshopper_DataTree_1_Flatten.htm
use nodes::data_tree::{PortTransform, apply_transform, flatten, flatten_owned};
use nodes::model::{Curve, MAX_ITEMS, Mesh, Tree, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

fn sample_tree() -> Tree {
    let curve = Arc::new(Curve {
        points: vec![[0.0, 0.0, 0.0]; 64],
        ..Curve::default()
    });
    Tree {
        branches: BTreeMap::from([
            (vec![0, 1], vec![Value::Number(3.0), Value::Curve(curve)]),
            (vec![0, 2], vec![]),
            (
                vec![1],
                vec![Value::Point([1.0, 2.0, 3.0]), Value::Number(-0.0)],
            ),
        ]),
    }
}

#[test]
fn flatten_owned_matches_borrowed_and_port_transform_for_mixed_tree() {
    let input = sample_tree();
    let unchanged = input.clone();
    let owned = flatten_owned(input.clone()).unwrap();
    assert_eq!(owned, flatten(&input).unwrap());
    assert_eq!(
        owned,
        apply_transform(&input, PortTransform::Flatten).unwrap()
    );
    assert_eq!(input, unchanged);
    assert_eq!(owned.branches.len(), 1);
    let values = &owned.branches[&vec![0]];
    assert!(matches!(values[0], Value::Number(3.0)));
    assert!(matches!(values[1], Value::Curve(_)));
    assert!(matches!(values[2], Value::Point([1.0, 2.0, 3.0])));
    match values[3] {
        Value::Number(v) => assert_eq!(v.to_bits(), (-0.0_f64).to_bits()),
        _ => panic!("signed zero type changed"),
    }
}

#[test]
fn empty_tree_and_explicit_empty_branches_keep_one_empty_zero_path() {
    for input in [
        Tree::default(),
        Tree {
            branches: BTreeMap::from([(vec![8], vec![])]),
        },
        Tree {
            branches: BTreeMap::from([(vec![0, 1], vec![]), (vec![3], vec![])]),
        },
    ] {
        let owned = flatten_owned(input.clone()).unwrap();
        assert_eq!(owned, flatten(&input).unwrap());
        assert_eq!(owned.branches, BTreeMap::from([(vec![0], Vec::new())]));
    }
}

#[test]
fn single_branch_reuses_the_exact_value_buffer() {
    let values = (0..MAX_ITEMS)
        .map(|n| Value::Number(n as f64))
        .collect::<Vec<_>>();
    let pointer = values.as_ptr();
    let capacity = values.capacity();
    let input = Tree {
        branches: BTreeMap::from([(vec![8, 9], values)]),
    };
    let result = flatten_owned(input).unwrap();
    let output = &result.branches[&vec![0]];
    assert_eq!(pointer, output.as_ptr());
    assert_eq!(capacity, output.capacity());
    assert_eq!(output.len(), MAX_ITEMS);
}

#[test]
fn mixed_branches_move_arc_handles_without_duplication() {
    let curve = Arc::new(Curve {
        points: vec![[1.0, 2.0, 3.0]; 32],
        ..Curve::default()
    });
    let source_ptr = Arc::as_ptr(&curve);
    let input = Tree {
        branches: BTreeMap::from([
            (vec![1], vec![Value::Curve(curve.clone())]),
            (vec![2], vec![]),
            (vec![10], vec![Value::Curve(curve.clone())]),
        ]),
    };
    let before = Arc::strong_count(&curve);
    let out = flatten_owned(input).unwrap();
    assert_eq!(Arc::strong_count(&curve), before);
    for item in &out.branches[&vec![0]] {
        match item {
            Value::Curve(handle) => assert_eq!(Arc::as_ptr(handle), source_ptr),
            _ => panic!("curve became another type"),
        }
    }
}

#[test]
fn invalid_paths_and_limits_are_rejected_before_owned_output() {
    let invalid = Tree {
        branches: BTreeMap::from([(vec![], vec![Value::Number(1.0)])]),
    };
    assert_eq!(
        flatten_owned(invalid.clone()).is_err(),
        flatten(&invalid).is_err()
    );

    let over_count = Tree {
        branches: BTreeMap::from([(vec![2], vec![Value::Number(1.0); MAX_ITEMS + 1])]),
    };
    assert!(flatten_owned(over_count).is_err());
}

#[test]
fn sparse_path_order_is_lexicographic_and_item_order_is_stable() {
    let input = Tree {
        branches: BTreeMap::from([
            (vec![1, 0], vec![Value::Number(10.0), Value::Number(11.0)]),
            (vec![0, 99], vec![Value::Number(2.0)]),
            (vec![2], vec![]),
            (vec![0, 1], vec![Value::Number(1.0)]),
        ]),
    };
    let got = flatten_owned(input).unwrap();
    assert_eq!(
        got.branches[&vec![0]],
        vec![
            Value::Number(1.0),
            Value::Number(2.0),
            Value::Number(10.0),
            Value::Number(11.0)
        ]
    );
}
