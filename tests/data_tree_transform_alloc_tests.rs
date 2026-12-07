use nodes::data_tree::{MAX_DEPTH, dispatch, entwine, flatten, graft, partition};
use nodes::model::{Curve, MAX_ITEMS, Tree, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

fn numbers(items: &[f64]) -> Vec<Value> {
    items.iter().copied().map(Value::Number).collect()
}

#[test]
fn mixed_depth_graft_and_partition_preserve_empty_and_collision_order() {
    let tree = Tree {
        branches: BTreeMap::from([
            (vec![2], numbers(&[10., 11., 12., 13.])),
            (vec![2, 0], vec![]),
            (vec![2, 2], numbers(&[20.])),
            (vec![9], vec![]),
        ]),
    };
    assert_eq!(
        graft(&tree).unwrap().branches,
        BTreeMap::from([
            (vec![2, 0], numbers(&[10.])),
            (vec![2, 1], numbers(&[11.])),
            (vec![2, 2], numbers(&[12.])),
            (vec![2, 2, 0], numbers(&[20.])),
            (vec![2, 3], numbers(&[13.])),
            (vec![9], vec![]),
        ])
    );
    assert_eq!(
        partition(&tree, 2).unwrap().branches,
        BTreeMap::from([
            (vec![2, 0], vec![]),
            (vec![2, 1], numbers(&[10., 11.])),
            (vec![2, 2], numbers(&[12., 13.])),
            (vec![2, 2, 0], numbers(&[20.])),
            (vec![9], vec![]),
        ])
    );
    assert!(partition(&tree, 0).is_err());
    assert_eq!(
        flatten(&tree).unwrap().branches,
        BTreeMap::from([(vec![0], numbers(&[10., 11., 12., 13., 20.]))])
    );
}

#[test]
fn entwine_prefix_and_varying_depths_do_not_reuse_stale_indices() {
    let first = Tree {
        branches: BTreeMap::from([
            (vec![1, 2, 3], numbers(&[1.])),
            (vec![2], vec![]),
            (vec![2, 7], numbers(&[2.])),
        ]),
    };
    let second = Tree {
        branches: BTreeMap::from([(vec![1], numbers(&[3.])), (vec![2, 7], vec![])]),
    };
    assert_eq!(
        entwine(&[first, Tree::default(), second]).unwrap().branches,
        BTreeMap::from([
            (vec![0, 1, 2, 3], numbers(&[1.])),
            (vec![0, 2], vec![]),
            (vec![0, 2, 7], numbers(&[2.])),
            (vec![2, 1], numbers(&[3.])),
            (vec![2, 2, 7], vec![]),
        ])
    );
}

#[test]
fn path_depth_boundary_preserves_existing_rejections() {
    let deep = vec![7; MAX_DEPTH];
    let valid = Tree {
        branches: BTreeMap::from([(vec![7; MAX_DEPTH - 1], numbers(&[1.]))]),
    };
    assert_eq!(
        graft(&valid).unwrap().branches.keys().next().unwrap().len(),
        MAX_DEPTH
    );
    assert_eq!(
        partition(&valid, 1)
            .unwrap()
            .branches
            .keys()
            .next()
            .unwrap()
            .len(),
        MAX_DEPTH
    );
    assert_eq!(
        entwine(std::slice::from_ref(&valid))
            .unwrap()
            .branches
            .keys()
            .next()
            .unwrap()
            .len(),
        MAX_DEPTH
    );
    let nonempty = Tree {
        branches: BTreeMap::from([(deep.clone(), numbers(&[1.]))]),
    };
    assert!(graft(&nonempty).is_err());
    assert!(partition(&nonempty, 1).is_err());
    assert!(entwine(&[nonempty]).is_err());
    let empty = Tree {
        branches: BTreeMap::from([(deep, vec![])]),
    };
    assert_eq!(graft(&empty).unwrap(), empty);
    assert_eq!(partition(&empty, 1).unwrap(), empty);
    assert!(entwine(&[empty]).is_err());
    let malformed = Tree {
        branches: BTreeMap::from([(vec![0; MAX_DEPTH + 1], vec![])]),
    };
    assert!(graft(&malformed).is_err());
    assert!(partition(&malformed, 1).is_err());
    assert!(entwine(&[malformed]).is_err());
}

#[test]
fn dispatch_matches_reference_with_empty_skewed_and_partial_patterns() {
    let patterns: &[&[bool]] = &[
        &[true],
        &[false],
        &[false, true],
        &[true, false, true, false, false],
        &[false, true, true, true, true, true, true],
    ];
    for len in [0, 1, 4, 11, 10_000, MAX_ITEMS] {
        let input: Vec<_> = (0..len).map(|i| Value::Number(i as f64)).collect();
        for pattern in patterns {
            let (yes, no): (Vec<_>, Vec<_>) = input
                .iter()
                .enumerate()
                .partition(|(i, _)| pattern[i % pattern.len()]);
            let yes: Vec<_> = yes.into_iter().map(|(_, v)| v.clone()).collect();
            let no: Vec<_> = no.into_iter().map(|(_, v)| v.clone()).collect();
            assert_eq!(dispatch(&input, pattern).unwrap(), (yes, no));
        }
    }
    assert!(dispatch(&[], &[]).is_err());
    assert!(dispatch(&vec![Value::Number(0.); MAX_ITEMS + 1], &[true]).is_err());
    let (yes, no) = dispatch(&numbers(&[-0., 0.]), &[true, false]).unwrap();
    assert_eq!(yes[0].number().unwrap().to_bits(), (-0.0f64).to_bits());
    assert_eq!(no[0].number().unwrap().to_bits(), 0.0f64.to_bits());
}

#[test]
fn large_tree_keeps_all_items_and_shared_geometry() {
    let payload = Arc::new(Curve {
        points: vec![[0., 0., 0.], [1., 0., 0.]],
        closed: false,
        geometry: None,
    });
    let tree = Tree {
        branches: BTreeMap::from([(
            vec![4, 7],
            vec![Value::Curve(Arc::clone(&payload)); 10_000],
        )]),
    };
    let grafted = graft(&tree).unwrap();
    assert_eq!(grafted.branches.len(), 10_000);
    assert_eq!(grafted.item_count(), 10_000);
    assert_eq!(grafted.branches[&vec![4, 7, 9_999]].len(), 1);
    let partitioned = partition(&tree, 3).unwrap();
    assert_eq!(partitioned.branches.len(), 3_334);
    assert_eq!(partitioned.branches[&vec![4, 7, 3_333]].len(), 1);
    let entwined = entwine(std::slice::from_ref(&tree)).unwrap();
    assert_eq!(entwined.branches[&vec![0, 4, 7]].len(), 10_000);
    let (yes, no) = dispatch(&tree.branches[&vec![4, 7]], &[true, false]).unwrap();
    assert_eq!((yes.len(), no.len()), (5_000, 5_000));
    for value in grafted
        .branches
        .values()
        .chain(partitioned.branches.values())
        .chain(entwined.branches.values())
        .flatten()
        .chain(&yes)
        .chain(&no)
    {
        let Value::Curve(curve) = value else {
            panic!("expected shared curve");
        };
        assert!(Arc::ptr_eq(curve, &payload));
    }
}
