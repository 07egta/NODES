//! GH1 Holistic Cross order from McNeel Chapter 2.4 (Fig. 49 and tutorial 2_4_1).
//! https://developer.rhino3d.com/en/guides/grasshopper/gh-algorithms-and-data-structures/data-structures/
//! The expected streams are literal; existing NODES branch topology is unchanged.
use nodes::data_tree::{self, ItemMatches, MatchMode};
use nodes::gh_sets::run_list;
use nodes::model::{MAX_ITEMS, NodeKind, Tree, Value};

fn values(items: &[f64]) -> Vec<Value> {
    items.iter().copied().map(Value::Number).collect()
}

fn tree(items: &[f64]) -> Tree {
    Tree {
        branches: [(vec![0], values(items))].into(),
    }
}

#[test]
fn holistic_two_ports_match_published_panel_order() {
    let a = values(&[1., 2.]);
    let b = values(&[1., 2., 3., 4., 5.]);
    let expected_a = values(&[1., 2., 1., 2., 1., 2., 1., 2., 1., 2.]);
    let expected_b = values(&[1., 1., 2., 2., 3., 3., 4., 4., 5., 5.]);
    let input = [tree(&[1., 2.]), tree(&[1., 2., 3., 4., 5.])];
    let output = data_tree::cross_reference(&input).unwrap();
    assert_eq!(output.len(), 2);
    assert_eq!(output[0].branches[&vec![0]], expected_a);
    assert_eq!(output[1].branches[&vec![0]], expected_b);
    let lists: [&[Value]; 2] = [&a, &b];
    assert_eq!(
        run_list(NodeKind::SetCrossA, &lists, &|| false).unwrap(),
        expected_a
    );
    assert_eq!(
        run_list(NodeKind::SetCrossB, &lists, &|| false).unwrap(),
        expected_b
    );
}

#[test]
fn holistic_three_ports_preserve_order_and_duplicate_positions() {
    let inputs = [tree(&[2., 1., 2.]), tree(&[90., 10.]), tree(&[100., 200.])];
    let want = vec![
        tree(&[2., 1., 2., 2., 1., 2., 2., 1., 2., 2., 1., 2.]),
        tree(&[90., 90., 90., 10., 10., 10., 90., 90., 90., 10., 10., 10.]),
        tree(&[
            100., 100., 100., 100., 100., 100., 200., 200., 200., 200., 200., 200.,
        ]),
    ];
    assert_eq!(data_tree::cross_reference(&inputs).unwrap(), want);
    assert_eq!(
        data_tree::match_reference(&inputs, MatchMode::Cross, &|| false).unwrap(),
        want
    );
    let a = values(&[2., 1., 2.]);
    let b = values(&[90., 10.]);
    let c = values(&[100., 200.]);
    let lists: [&[Value]; 3] = [&a, &b, &c];
    let mut iter = ItemMatches::new(&lists, MatchMode::Cross, MAX_ITEMS).unwrap();
    let expected = [
        (0, 0, 0),
        (1, 0, 0),
        (2, 0, 0),
        (0, 1, 0),
        (1, 1, 0),
        (2, 1, 0),
        (0, 0, 1),
        (1, 0, 1),
        (2, 0, 1),
        (0, 1, 1),
        (1, 1, 1),
        (2, 1, 1),
    ];
    assert_eq!(iter.cardinality(), expected.len());
    let mut args = Vec::with_capacity(3);
    for (i, j, k) in expected {
        assert!(iter.next_into(&mut args));
        assert_eq!(args.len(), 3);
        assert!(std::ptr::eq(args[0], &a[i]));
        assert!(std::ptr::eq(args[1], &b[j]));
        assert!(std::ptr::eq(args[2], &c[k]));
    }
    assert!(!iter.next_into(&mut args));
    assert!(args.is_empty());
}

#[test]
fn holistic_swapped_singleton_and_empty_lanes_keep_cardinality() {
    let a = tree(&[10., 20., 30.]);
    let b = tree(&[1., 2.]);
    let singleton = tree(&[7.]);
    let expected = vec![
        tree(&[10., 20., 30., 10., 20., 30.]),
        tree(&[7., 7., 7., 7., 7., 7.]),
        tree(&[1., 1., 1., 2., 2., 2.]),
        tree(&[7., 7., 7., 7., 7., 7.]),
    ];
    assert_eq!(
        data_tree::cross_reference(&[a.clone(), singleton.clone(), b.clone(), singleton]).unwrap(),
        expected
    );
    let empty = tree(&[]);
    assert_eq!(
        data_tree::cross_reference(&[a, empty.clone(), b]).unwrap(),
        vec![empty.clone(), empty.clone(), empty]
    );
}
