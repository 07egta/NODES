//! Independent, literal Cull Pattern contracts; no Dispatch or shared tree implementation.
//! GH: https://grasshopperdocs.com/components/grasshoppersets/cullPattern.html
//! NODES-specific numeric and empty-pattern policy is documented separately.

use nodes::engine::Evaluator;
use nodes::gh_nodes::run_list;
use nodes::model::{Graph, NodeKind, Tree, Value};

fn nums(values: &[f64]) -> Vec<Value> {
    values.iter().copied().map(Value::Number).collect()
}

fn cull(data: &[Value], mask: &[Value]) -> Result<Vec<Value>, String> {
    run_list(NodeKind::CullPattern, &[data, mask], &|| false)
}

fn assert_cull(data: &[f64], mask: &[f64], expected: &[f64]) {
    assert_eq!(
        cull(&nums(data), &nums(mask)).unwrap(),
        nums(expected),
        "data={data:?}, mask={mask:?}"
    );
}

#[test]
fn true_keeps_false_removes_and_the_mask_cycles_from_the_start() {
    let data = [10., 20., 30., 40., 50., 60., 70.];
    assert_cull(&data, &[1., 0.], &[10., 30., 50., 70.]);
    assert_cull(&data, &[0., 1.], &[20., 40., 60.]);
    assert_cull(&data, &[0., 0., 1., 1.], &[30., 40., 70.]);
    assert_cull(&data, &[1., 0., 0.], &[10., 40., 70.]);
}

#[test]
fn equal_and_longer_masks_do_not_duplicate_or_extend_the_data() {
    assert_cull(&[9., 4., 7., 2.], &[0., 1., 1., 0.], &[4., 7.]);
    assert_cull(&[9., 4.], &[0., 1., 1., 1.], &[4.]);
    assert_cull(&[9., 4.], &[0., 0., 1., 1.], &[]);
    assert_cull(&[9.], &[1., 0., 1.], &[9.]);
    assert_cull(&[9.], &[0., 1., 1.], &[]);
}

#[test]
fn empty_singleton_and_constant_masks() {
    let data = [4., 2., 4., 8.];
    assert_cull(&data, &[1.], &data);
    assert_cull(&data, &[0.], &[]);
    assert_cull(&data, &[1., 1.], &data);
    assert_cull(&data, &[0., 0.], &[]);
    // Explicit NODES empty-mask policy, not an observed GH runtime result.
    assert_cull(&data, &[], &[]);
    assert_cull(&[], &[1., 0.], &[]);
    assert_cull(&[], &[], &[]);
}

#[test]
fn generic_items_keep_their_type_order_and_duplicates() {
    let point = Value::Point([1., 2., 3.]);
    let other = Value::Point([-4., 5., 6.]);
    let data = [
        point.clone(),
        Value::Number(8.),
        point.clone(),
        Value::Number(3.),
        other.clone(),
        Value::Number(8.),
        Value::Number(-2.),
    ];
    assert_eq!(
        cull(&data, &nums(&[1., 0., 1.])).unwrap(),
        vec![
            point.clone(),
            point,
            Value::Number(3.),
            Value::Number(8.),
            Value::Number(-2.)
        ]
    );
    assert_eq!(
        cull(&data, &nums(&[0., 1., 0.])).unwrap(),
        vec![Value::Number(8.), other]
    );
}

#[test]
fn numeric_mask_policy_and_invalid_values_are_explicit() {
    // NODES represents Boolean masks with finite numbers; signed zero is false.
    assert_cull(&[1., 2., 3., 4., 5.], &[-0., -2., 0.25], &[2., 3., 5.]);
    let data = nums(&[10., 20.]);
    for bad in [
        Value::Number(f64::NAN),
        Value::Number(f64::INFINITY),
        Value::Number(f64::NEG_INFINITY),
        Value::Point([0.; 3]),
    ] {
        assert!(cull(&data, &[Value::Number(1.), bad]).is_err());
    }
    assert!(run_list(NodeKind::CullPattern, &[&data, &nums(&[1.])], &|| true).is_err());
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
fn graph_keeps_sparse_paths_and_restarts_the_mask_per_branch() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let pattern = graph.add(NodeKind::Number, [0., 100.]).unwrap();
    let target = graph.add(NodeKind::CullPattern, [200., 0.]).unwrap();
    graph
        .bake_node(
            source,
            &tree(&[
                (&[2, 3], &[11., 12., 13.]),
                (&[5], &[21., 22., 23., 24.]),
                (&[8], &[31., 32.]),
                (&[9, 1], &[]),
            ]),
        )
        .unwrap();
    graph
        .bake_node(
            pattern,
            &tree(&[
                (&[2, 3], &[1., 0.]),
                (&[5], &[1., 0.]),
                (&[8], &[]),
                (&[9, 1], &[1.]),
            ]),
        )
        .unwrap();
    graph.connect(source, target, "list").unwrap();
    graph.connect(pattern, target, "pattern").unwrap();
    graph.validate().unwrap();

    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert!(!result.cancelled);
    assert_eq!(
        result.outputs[&target],
        Ok(tree(&[
            (&[2, 3], &[11., 13.]),
            (&[5], &[21., 23.]),
            (&[8], &[]),
            (&[9, 1], &[]),
        ]))
    );
}
