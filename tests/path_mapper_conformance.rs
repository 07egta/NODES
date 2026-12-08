use nodes::data_tree::{self, Tree};
use nodes::data_tree_nodes::run_tree;
use nodes::model::{Graph, NodeKind, Value};

fn numbers(branches: &[(&[u32], &[f64])]) -> Tree {
    Tree {
        branches: branches
            .iter()
            .map(|(path, values)| {
                (
                    path.to_vec(),
                    values.iter().map(|value| Value::Number(*value)).collect(),
                )
            })
            .collect(),
    }
}

#[test]
fn path_variables_reorder_and_repeated_variables_constrain_matches() {
    let input = numbers(&[
        (&[1, 2, 1], &[10.]),
        (&[1, 2, 3], &[20.]),
        (&[4, 5, 4], &[30.]),
    ]);
    assert_eq!(
        data_tree::path_mapper(&input, "{A;B;A}->{B;A}").unwrap(),
        numbers(&[
            (&[2, 1], &[10.]),
            (&[1, 2, 3], &[20.]),
            (&[5, 4], &[30.]),
        ])
    );
}

#[test]
fn path_mapper_supports_arithmetic_and_conditional_expressions() {
    let input = numbers(&[
        (&[3, 0], &[10.]),
        (&[3, 1], &[11.]),
        (&[3, 2], &[12.]),
        (&[3, 3], &[13.]),
    ]);
    assert_eq!(
        data_tree::path_mapper(&input, "{A;B}->{A;(B%2)+1}").unwrap(),
        numbers(&[
            (&[3, 1], &[10., 12.]),
            (&[3, 2], &[11., 13.]),
        ])
    );
    assert_eq!(
        data_tree::path_mapper(&input, "{A;B}->{A;if(B<2,0,2)}").unwrap(),
        numbers(&[
            (&[3, 0], &[10., 11.]),
            (&[3, 2], &[12., 13.]),
        ])
    );
}

#[test]
fn path_mapper_uses_documented_tree_constants() {
    let input = numbers(&[
        (&[10, 4], &[1., 2.]),
        (&[10, 9], &[3.]),
        (&[20, 4], &[4., 5., 6.]),
    ]);
    assert_eq!(
        data_tree::path_mapper(
            &input,
            "{A;B}->{path_index;item_count;path_count;A}"
        )
        .unwrap(),
        numbers(&[
            (&[0, 2, 3, 10], &[1., 2.]),
            (&[1, 1, 3, 10], &[3.]),
            (&[2, 3, 3, 20], &[4., 5., 6.]),
        ])
    );
}

#[test]
fn path_mapper_can_move_item_index_into_path_components() {
    let input = numbers(&[
        (&[5, 2], &[10., 11., 12.]),
        (&[5, 7], &[20., 21.]),
    ]);
    assert_eq!(
        data_tree::path_mapper(&input, "{A;B}(i)->{A;B;i}").unwrap(),
        numbers(&[
            (&[5, 2, 0], &[10.]),
            (&[5, 2, 1], &[11.]),
            (&[5, 2, 2], &[12.]),
            (&[5, 7, 0], &[20.]),
            (&[5, 7, 1], &[21.]),
        ])
    );
}

#[test]
fn path_mapper_can_move_path_components_into_dense_item_indices() {
    let input = numbers(&[
        (&[1, 0], &[10., 11.]),
        (&[1, 1], &[20., 21.]),
        (&[1, 2], &[30., 31.]),
    ]);
    assert_eq!(
        data_tree::path_mapper(&input, "{A;B}(i)->{A;i}(B)").unwrap(),
        numbers(&[
            (&[1, 0], &[10., 20., 30.]),
            (&[1, 1], &[11., 21., 31.]),
        ])
    );
}

#[test]
fn path_mapper_preserves_mixed_depth_sparse_and_empty_unmatched_branches() {
    let input = numbers(&[
        (&[4], &[]),
        (&[4, 2], &[20.]),
        (&[9, 2], &[]),
        (&[20, 8, 3], &[30.]),
    ]);
    assert_eq!(
        data_tree::path_mapper(&input, "{A;B}->{B}").unwrap(),
        numbers(&[
            (&[2], &[20.]),
            (&[4], &[]),
            (&[20, 8, 3], &[30.]),
        ])
    );
}

#[test]
fn path_mapper_collisions_append_in_numeric_source_order_and_rules_are_ordered() {
    let input = numbers(&[
        (&[2, 0], &[20.]),
        (&[1, 0], &[10.]),
        (&[0, 7], &[70.]),
        (&[1, 7], &[17.]),
    ]);
    assert_eq!(
        data_tree::path_mapper(&input, "{A;B}->{0}").unwrap(),
        numbers(&[(&[0], &[70., 10., 17., 20.])])
    );
    assert_eq!(
        data_tree::path_mapper(&input, "{0;A}->{1;A}|{A;7}->{2;A}").unwrap(),
        numbers(&[
            (&[1, 7], &[70.]),
            (&[2, 1], &[17.]),
            (&[1, 0], &[10.]),
            (&[2, 2], &[20.]),
        ])
    );
}

#[test]
fn path_mapper_rejects_sparse_or_duplicate_explicit_item_indices() {
    let sparse = numbers(&[
        (&[1, 0], &[10.]),
        (&[1, 2], &[30.]),
    ]);
    let error = data_tree::path_mapper(&sparse, "{A;B}(i)->{A;i}(B)").unwrap_err();
    assert!(error.contains("要素indexに空き"));

    let duplicate = numbers(&[
        (&[1, 0], &[10.]),
        (&[2, 0], &[20.]),
    ]);
    let error = data_tree::path_mapper(&duplicate, "{A;B}(i)->{0;i}(B)").unwrap_err();
    assert!(error.contains("重複"));

    let empty = numbers(&[(&[1, 0], &[])]);
    let error = data_tree::path_mapper(&empty, "{A;B}(i)->{A;i}").unwrap_err();
    assert!(error.contains("空枝"));
}

#[test]
fn path_mapper_diagnostics_identify_rule_and_invalid_expression() {
    let input = numbers(&[(&[1], &[10.])]);
    let undefined = data_tree::path_mapper(&input, "{A}->{B}").unwrap_err();
    assert!(undefined.contains("規則 1"));
    assert!(undefined.contains("未定義"));

    let division = data_tree::path_mapper(&input, "{A}->{A/0}").unwrap_err();
    assert!(division.contains("0 による除算"));

    let fractional = data_tree::path_mapper(&input, "{A}->{A/2}").unwrap_err();
    assert!(fractional.contains("整数"));

    for invalid in [
        "",
        "|{A}->{A}",
        "{A}->{A}|",
        "{A}->{A}||{B}->{B}",
        "{A}->{A+}",
        "{A}->{A;}",
        "{A}->{unknown(A)}",
        "{A}(j)->{A}",
        "{A}->{A;A",
    ] {
        assert!(
            data_tree::path_mapper(&input, invalid).is_err(),
            "invalid expression was accepted: {invalid}"
        );
    }
}

#[test]
fn path_mapper_enforces_path_depth_and_integer_boundaries() {
    let max = i32::MAX as u32;
    let input = numbers(&[(&[max], &[1.])]);
    assert_eq!(
        data_tree::path_mapper(&input, "{A}->{A}").unwrap(),
        input
    );
    assert!(
        data_tree::path_mapper(&input, "{A}->{A+1}")
            .unwrap_err()
            .contains("2147483647")
    );

    let too_deep = format!(
        "{{A}}->{{{}}}",
        std::iter::repeat_n("A", 33).collect::<Vec<_>>().join(";")
    );
    assert!(data_tree::path_mapper(&input, &too_deep).is_err());
}

#[test]
fn path_mapper_expression_is_available_through_existing_node_adapter() {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::PathMapper, [0., 0.]).unwrap();
    graph.node_mut(id).unwrap().script = "{A;B}->{A;B+1}".into();
    let input = numbers(&[(&[3, 4], &[9.])]);
    assert_eq!(
        run_tree(graph.node(id).unwrap(), &[input], &|| false).unwrap(),
        numbers(&[(&[3, 5], &[9.])])
    );
}
