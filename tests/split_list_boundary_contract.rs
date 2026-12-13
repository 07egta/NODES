//! Fixed boundary expectations for the legacy one-output Split List aliases.
use nodes::engine::Evaluator;
use nodes::gh_gaps2::run_list;
use nodes::model::{Graph, NodeKind as K, Tree, Value};

fn split(kind: K, list: &[Value], index: f64) -> Result<Vec<Value>, String> {
    let setting = [Value::Number(index)];
    run_list(kind, &[list, &setting], &|| false)
}

fn numbers(values: &[f64]) -> Vec<Value> {
    values.iter().copied().map(Value::Number).collect()
}

#[test]
fn split_head_and_tail_cover_zero_interior_end_and_oversized_indices() {
    let list = vec![
        Value::Point([1., 2., 3.]),
        Value::Number(7.),
        Value::Point([-1., 0., 4.]),
    ];
    let cases = [
        (0., vec![], list.clone()),
        (1., vec![list[0].clone()], list[1..].to_vec()),
        (2., list[..2].to_vec(), list[2..].to_vec()),
        (3., list.clone(), vec![]),
        (4., list.clone(), vec![]),
        (i32::MAX as f64, list.clone(), vec![]),
    ];
    for (index, expected_head, expected_tail) in cases {
        assert_eq!(
            split(K::SetSplitHead, &list, index),
            Ok(expected_head),
            "head at index {index}"
        );
        assert_eq!(
            split(K::SetSplitTail, &list, index),
            Ok(expected_tail),
            "tail at index {index}"
        );
    }
}

#[test]
fn empty_lists_and_empty_branches_remain_empty_at_all_valid_indices() {
    let empty: Vec<Value> = Vec::new();
    for index in [0., 1., 100., i32::MAX as f64] {
        assert!(split(K::SetSplitHead, &empty, index).unwrap().is_empty());
        assert!(split(K::SetSplitTail, &empty, index).unwrap().is_empty());
    }
}

#[test]
fn negative_fractional_nonfinite_and_unrepresentable_indices_are_rejected() {
    let list = numbers(&[10., 20., 30.]);
    let invalid = [
        -1.,
        f64::from(i32::MIN),
        1.5,
        f64::from(i32::MAX) + 1.,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::MAX,
    ];
    for kind in [K::SetSplitHead, K::SetSplitTail] {
        for index in invalid {
            assert!(
                split(kind, &list, index).is_err(),
                "{kind:?} should reject index {index}"
            );
        }
        assert!(run_list(kind, &[&list], &|| false).is_err());
        let wrong_type = [Value::Point([0., 0., 0.])];
        assert!(run_list(kind, &[&list, &wrong_type], &|| false).is_err());
    }
}

#[test]
fn graph_evaluation_preserves_sparse_paths_and_explicit_empty_branches() {
    let mut graph = Graph::default();
    let source = graph.add(K::Number, [0.; 2]).unwrap();
    let input = Tree {
        branches: [
            (vec![2, 4], numbers(&[10., 20., 30.])),
            (vec![8], vec![]),
            (vec![11, 2], numbers(&[4., 1.])),
        ]
        .into(),
    };
    graph.bake_node(source, &input).unwrap();

    let head = graph.add(K::SetSplitHead, [0.; 2]).unwrap();
    graph.connect(source, head, "list").unwrap();
    graph
        .node_mut(head)
        .unwrap()
        .params
        .insert("index".into(), 2.);

    let tail = graph.add(K::SetSplitTail, [0.; 2]).unwrap();
    graph.connect(source, tail, "list").unwrap();
    graph
        .node_mut(tail)
        .unwrap()
        .params
        .insert("index".into(), 2.);

    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        result.outputs[&head],
        Ok(Tree {
            branches: [
                (vec![2, 4], numbers(&[10., 20.])),
                (vec![8], vec![]),
                (vec![11, 2], numbers(&[4., 1.])),
            ]
            .into(),
        })
    );
    assert_eq!(
        result.outputs[&tail],
        Ok(Tree {
            branches: [
                (vec![2, 4], numbers(&[30.])),
                (vec![8], vec![]),
                (vec![11, 2], vec![]),
            ]
            .into(),
        })
    );
}
