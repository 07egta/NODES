//! GH1 Repeat Last examples and the existing NODES SetMatchLength contract.
use nodes::data_tree::MATCH_PARAM;
use nodes::engine::Evaluator;
use nodes::gh_sets::run_list;
use nodes::model::{Graph, MAX_ITEMS, Mesh, NodeKind, Tree, Value};
use std::sync::Arc;

fn nums(values: &[f64]) -> Vec<Value> {
    values.iter().copied().map(Value::Number).collect()
}

fn longest(first: &[Value], other: &[Value]) -> Vec<Value> {
    run_list(
        NodeKind::SetMatchLength,
        &[first, other, &[Value::Number(0.)]],
        &|| false,
    )
    .unwrap()
}

#[test]
fn repeat_last_not_cycle_or_repeat_first() {
    let a = nums(&[1., 2., 3.]);
    let b = nums(&[10., 20., 30., 40., 50., 60., 70.]);
    assert_eq!(longest(&a, &b), nums(&[1., 2., 3., 3., 3., 3., 3.]));
    assert_eq!(longest(&b, &a), b);
    assert_eq!(longest(&a, &a), a);
}

#[test]
fn empty_streams_keep_the_existing_node_policy() {
    let a = nums(&[1., 2.]);
    assert!(longest(&[], &[]).is_empty());
    assert!(longest(&[], &a).is_empty());
    assert_eq!(longest(&a, &[]), a);
}

#[test]
fn singleton_and_nearly_equal_lists_at_item_limit() {
    let other = vec![Value::Number(99.); MAX_ITEMS];
    for n in [1, 2, MAX_ITEMS / 2 + 1, MAX_ITEMS - 1, MAX_ITEMS] {
        let first: Vec<_> = (0..n).map(|i| Value::Number(i as f64)).collect();
        let result = longest(&first, &other);
        assert_eq!(result.len(), MAX_ITEMS);
        assert_eq!(&result[..n], &first);
        assert!(result[n..].iter().all(|value| value == &first[n - 1]));
    }
}

#[test]
fn mixed_values_preserve_order_bits_and_shared_geometry() {
    let mesh = Arc::new(Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        triangles: vec![[0, 1, 2]],
    });
    let first = [
        Value::Number(-0.),
        Value::Point([2., 3., 4.]),
        Value::Mesh(mesh.clone()),
    ];
    let other = vec![Value::Number(1.); 127];
    let result = longest(&first, &other);
    assert_eq!(result.len(), 127);
    assert_eq!(&result[..first.len()], &first);
    assert_eq!(result[0].number().unwrap().to_bits(), (-0.0_f64).to_bits());
    for value in &result[2..] {
        let Value::Mesh(actual) = value else {
            panic!("expected mesh");
        };
        assert!(Arc::ptr_eq(actual, &mesh));
    }
}

#[test]
fn over_limit_and_invalid_setting_still_fail_before_padding() {
    let first = nums(&[1.]);
    let oversized = vec![Value::Number(0.); MAX_ITEMS + 1];
    let mode = nums(&[0.]);
    assert!(
        run_list(
            NodeKind::SetMatchLength,
            &[&first, &oversized, &mode],
            &|| false
        )
        .is_err()
    );
    assert!(
        run_list(
            NodeKind::SetMatchLength,
            &[&[], &oversized, &mode],
            &|| false
        )
        .is_err()
    );
    assert!(
        run_list(
            NodeKind::SetMatchLength,
            &[&first, &first, &[]],
            &|| false
        )
        .is_err()
    );
    assert!(
        run_list(
            NodeKind::SetMatchLength,
            &[&first, &first, &mode],
            &|| true
        )
        .is_err()
    );
}

fn tree(branches: &[(&[u32], &[f64])]) -> Tree {
    Tree {
        branches: branches
            .iter()
            .map(|(path, values)| (path.to_vec(), nums(values)))
            .collect(),
    }
}

#[test]
fn graph_preserves_sparse_paths_empty_branch_and_last_branch_broadcast() {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let b = graph.add(NodeKind::Number, [0., 200.]).unwrap();
    let node = graph.add(NodeKind::SetMatchLength, [300., 0.]).unwrap();
    graph
        .bake_node(
            a,
            &tree(&[(&[2], &[1., 2.]), (&[4, 0], &[]), (&[9, 0], &[9.])]),
        )
        .unwrap();
    graph
        .bake_node(
            b,
            &tree(&[(&[0], &[10., 20., 30., 40.]), (&[1], &[5., 6., 7.])]),
        )
        .unwrap();
    graph.connect(a, node, "list").unwrap();
    graph.connect(b, node, "other").unwrap();
    graph
        .node_mut(node)
        .unwrap()
        .params
        .insert(MATCH_PARAM.into(), 0.);
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        result.outputs[&node],
        Ok(tree(&[
            (&[2], &[1., 2., 2., 2.]),
            (&[4, 0], &[]),
            (&[9, 0], &[9., 9., 9.])
        ]))
    );
}
