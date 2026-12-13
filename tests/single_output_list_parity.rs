//! Fixed public-spec expectations for single-output list operations.
use nodes::engine::Evaluator;
use nodes::gh_nodes::run_list;
use nodes::model::{Graph, MAX_ITEMS, NodeKind, Tree, Value};
use nodes::persistence::{Project, decode_project};

fn nums(values: &[f64]) -> Vec<Value> {
    values.iter().copied().map(Value::Number).collect()
}

fn shift(data: &[Value], offset: f64, wrap: bool) -> Result<Vec<Value>, String> {
    run_list(
        NodeKind::ShiftList,
        &[data, &nums(&[offset]), &nums(&[u8::from(wrap) as f64])],
        &|| false,
    )
}

fn subset(data: &[Value], start: f64, count: f64, wrap: bool) -> Result<Vec<Value>, String> {
    run_list(
        NodeKind::SubList,
        &[
            data,
            &nums(&[start]),
            &nums(&[count]),
            &nums(&[u8::from(wrap) as f64]),
        ],
        &|| false,
    )
}

fn item(data: &[Value], indices: &[f64], wrap: bool) -> Result<Vec<Value>, String> {
    run_list(
        NodeKind::ListItem,
        &[data, &nums(indices), &nums(&[u8::from(wrap) as f64])],
        &|| false,
    )
}

#[test]
fn shift_direction_and_wrapping_have_literal_expected_order() {
    let data = nums(&[10., 20., 30., 40.]);
    for (offset, wrap, expected) in [
        (1., true, &[20., 30., 40., 10.][..]),
        (-1., true, &[40., 10., 20., 30.][..]),
        (5., true, &[20., 30., 40., 10.][..]),
        (-5., true, &[40., 10., 20., 30.][..]),
        (4., true, &[10., 20., 30., 40.][..]),
        (-4., true, &[10., 20., 30., 40.][..]),
        (0., false, &[10., 20., 30., 40.][..]),
        (1., false, &[20., 30., 40.][..]),
        (-1., false, &[10., 20., 30.][..]),
        (4., false, &[][..]),
        (-5., false, &[][..]),
    ] {
        assert_eq!(shift(&data, offset, wrap).unwrap(), nums(expected));
    }
}

#[test]
fn subset_wrap_and_clip_have_literal_expected_order() {
    let data = nums(&[10., 20., 30., 40.]);
    for (start, count, wrap, expected) in [
        (1., 2., false, &[20., 30.][..]),
        (3., 3., false, &[40.][..]),
        (4., 2., false, &[][..]),
        (-2., 3., false, &[10.][..]),
        (-5., 2., false, &[][..]),
        (-1., 3., true, &[40., 10., 20.][..]),
        (5., 2., true, &[20., 30.][..]),
        (3., 6., true, &[40., 10., 20., 30., 40., 10.][..]),
        (0., 0., true, &[][..]),
        (0., 0., false, &[][..]),
    ] {
        assert_eq!(subset(&data, start, count, wrap).unwrap(), nums(expected));
    }
    // Legacy direct callers still supply exactly the original three inputs.
    assert_eq!(
        run_list(
            NodeKind::SubList,
            &[&data, &nums(&[3.]), &nums(&[3.])],
            &|| false,
        )
        .unwrap(),
        nums(&[40.])
    );
}

#[test]
fn item_negative_indices_and_out_of_range_errors() {
    let data = nums(&[10., 20., 30., 40.]);
    assert_eq!(
        item(&data, &[-1., -5., 4., 0., -4., 2., 2.], true).unwrap(),
        nums(&[40., 40., 10., 10., 10., 30., 30.])
    );
    assert_eq!(item(&data, &[3., 0.], false).unwrap(), nums(&[40., 10.]));
    for index in [-1., 4., -5.] {
        assert!(item(&data, &[index], false).is_err());
    }
    assert!(item(&data, &[], true).unwrap().is_empty());
}

#[test]
fn empty_singleton_and_generic_values() {
    for wrap in [false, true] {
        assert!(shift(&[], -1., wrap).unwrap().is_empty());
        assert!(subset(&[], -1., 2., wrap).unwrap().is_empty());
        assert!(item(&[], &[-1.], wrap).unwrap().is_empty());
    }
    let one = [Value::Point([3., 4., 5.])];
    assert_eq!(shift(&one, -5., true).unwrap(), one);
    assert!(shift(&one, 1., false).unwrap().is_empty());
    assert!(shift(&one, -1., false).unwrap().is_empty());
    assert_eq!(item(&one, &[-99.], true).unwrap(), one);
    assert!(item(&one, &[-1.], false).is_err());
    assert_eq!(
        subset(&one, -5., 3., true).unwrap(),
        vec![one[0].clone(); 3]
    );
    assert_eq!(subset(&one, 0., 3., false).unwrap(), one);
    let data = vec![Value::Point([1., 2., 3.]), Value::Number(7.)];
    assert_eq!(
        run_list(NodeKind::ReverseList, &[&data], &|| false).unwrap(),
        vec![Value::Number(7.), Value::Point([1., 2., 3.])]
    );
    for (input, count) in [(&[][..], 0.), (&one[..], 1.), (&data[..], 2.)] {
        assert_eq!(
            run_list(NodeKind::ListLength, &[input], &|| false).unwrap(),
            nums(&[count])
        );
    }
    assert!(
        run_list(NodeKind::ReverseList, &[&[]], &|| false)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        run_list(NodeKind::ReverseList, &[&one], &|| false).unwrap(),
        one
    );
}

#[test]
fn integer_and_allocation_boundaries() {
    let data = nums(&[10., 20., 30.]);
    for invalid in [0.5, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX] {
        assert!(shift(&data, invalid, true).is_err());
        assert!(item(&data, &[invalid], true).is_err());
        assert!(subset(&data, invalid, 1., true).is_err());
        assert!(subset(&data, 0., invalid, true).is_err());
    }
    assert!(subset(&data, 0., -1., true).is_err());
    assert!(subset(&data, 0., (MAX_ITEMS + 1) as f64, true).is_err());
    assert_eq!(
        subset(&data, 0., (MAX_ITEMS + 1) as f64, false).unwrap(),
        data
    );
    assert_eq!(
        shift(&data, 9_007_199_254_740_992., true).unwrap(),
        nums(&[30., 10., 20.])
    );
    assert!(
        shift(&data, -9_007_199_254_740_992., false)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn saved_graph_keeps_branch_paths_empty_branches_and_legacy_defaults() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let tree = Tree {
        branches: [
            (vec![2, 3], nums(&[10., 20., 30.])),
            (vec![5], nums(&[70.])),
            (vec![8, 1], vec![]),
        ]
        .into(),
    };
    graph.bake_node(source, &tree).unwrap();
    let mut add = |kind| {
        let id = graph.add(kind, [0.; 2]).unwrap();
        graph.connect(source, id, "list").unwrap();
        id
    };
    let shifted = add(NodeKind::ShiftList);
    let reversed = add(NodeKind::ReverseList);
    let length = add(NodeKind::ListLength);
    let legacy = add(NodeKind::SubList);
    let wrapped = add(NodeKind::SubList);
    graph
        .node_mut(shifted)
        .unwrap()
        .params
        .insert("offset".into(), -1.);
    for id in [legacy, wrapped] {
        let params = &mut graph.node_mut(id).unwrap().params;
        params.insert("start".into(), 1.);
        params.insert("count".into(), 4.);
        params.remove("wrap");
    }
    graph
        .node_mut(wrapped)
        .unwrap()
        .params
        .insert("wrap".into(), 1.);
    let bytes = serde_json::to_vec(&Project::new("list parity", graph)).unwrap();
    let graph = decode_project(&bytes).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    for (id, a, b, c) in [
        (shifted, &[30., 10., 20.][..], &[70.][..], &[][..]),
        (reversed, &[30., 20., 10.][..], &[70.][..], &[][..]),
        (length, &[3.][..], &[1.][..], &[0.][..]),
        (legacy, &[20., 30.][..], &[][..], &[][..]),
        (wrapped, &[20., 30., 10., 20.][..], &[70.; 4][..], &[][..]),
    ] {
        assert_eq!(
            result.outputs[&id],
            Ok(Tree {
                branches: [
                    (vec![2, 3], nums(a)),
                    (vec![5], nums(b)),
                    (vec![8, 1], nums(c)),
                ]
                .into(),
            })
        );
    }
}
