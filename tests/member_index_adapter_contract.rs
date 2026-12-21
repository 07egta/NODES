//! Public search-node adapter contract; not a native Grasshopper runtime oracle.
use nodes::data_tree_nodes::run_list;
use nodes::model::{MAX_ITEMS, MAX_TOTAL_WEIGHT, NodeKind, Value};

fn numbers(values: &[f64]) -> Vec<Value> {
    values.iter().copied().map(Value::Number).collect()
}

fn search(list: &[Value], queries: &[Value]) -> Vec<Value> {
    run_list(
        NodeKind::MemberIndex,
        &[list, queries],
        MAX_ITEMS,
        MAX_TOTAL_WEIGHT,
        &|| false,
    )
    .unwrap()
}

#[test]
fn member_index_public_adapter_projects_occurrences_in_query_order() {
    let list = numbers(&[8., 3., 8., 5., 3., 8.]);
    let queries = numbers(&[3., 99., 8., 3., 5.]);
    // Literal expectations, not produced by the implementation's equality loop.
    let expected: [&[f64]; 5] = [&[1., 4.], &[], &[0., 2., 5.], &[1., 4.], &[3.]];
    for (query, indices) in queries.iter().zip(expected) {
        assert_eq!(search(&list, std::slice::from_ref(query)), numbers(indices));
    }
    // The legacy adapter concatenates results, losing the missing query's group.
    assert_eq!(
        search(&list, &queries),
        numbers(&[1., 4., 0., 2., 5., 1., 4., 3.])
    );
}

#[test]
fn member_index_public_adapter_keeps_number_and_point_types_distinct() {
    let list = [
        Value::Number(2.),
        Value::Point([2., 0., 0.]),
        Value::Number(2.0),
        Value::Point([2., 0., 0.]),
        Value::Number(2.25),
    ];
    assert_eq!(search(&list, &numbers(&[2.])), numbers(&[0., 2.]));
    assert_eq!(
        search(&list, &[Value::Point([2., 0., 0.])]),
        numbers(&[1., 3.])
    );
    assert_eq!(search(&list, &numbers(&[2.25])), numbers(&[4.]));
    assert!(search(&list, &numbers(&[2.5])).is_empty());
}

#[test]
fn member_index_public_adapter_empty_and_budget_boundaries() {
    let list = numbers(&[5., 5., 1.]);
    let queries = numbers(&[5., 5.]);
    assert!(search(&[], &queries).is_empty());
    assert!(search(&list, &[]).is_empty());
    let inputs = [list.as_slice(), queries.as_slice()];
    let run =
        |remaining, weight| run_list(NodeKind::MemberIndex, &inputs, remaining, weight, &|| false);
    assert_eq!(run(4, 4).unwrap(), numbers(&[0., 1., 0., 1.]));
    assert!(run(3, 4).is_err());
    assert!(run(4, 3).is_err());
    assert!(
        run_list(
            NodeKind::MemberIndex,
            &inputs,
            MAX_ITEMS,
            MAX_TOTAL_WEIGHT,
            &|| { true }
        )
        .is_err()
    );
}
