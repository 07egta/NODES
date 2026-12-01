use nodes::{
    engine::Evaluator,
    model::{Graph, MAX_ITEMS, NodeKind, Tree, Value},
    persistence::{Project, decode_project},
};

const LENGTH: usize = 9002;
fn pt(i: usize) -> Value {
    Value::Point([i as f64, 7., -2.])
}
fn vals(data: &[f64]) -> Vec<Value> {
    data.iter().copied().map(Value::Number).collect()
}
fn tree(data: &[f64], small: &[f64]) -> Tree {
    Tree {
        branches: [
            (vec![2, 3], vals(data)),
            (vec![5], vals(small)),
            (vec![8, 1], vec![]),
        ]
        .into(),
    }
}

#[test]
fn saved_list_item_reaches_the_second_half_of_a_supported_branch() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Point, [0.; 2]).unwrap();
    let index_wrap = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let index_exact = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let index_invalid = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let wrap = graph.add(NodeKind::ListItem, [0.; 2]).unwrap();
    let exact = graph.add(NodeKind::ListItem, [0.; 2]).unwrap();
    let invalid = graph.add(NodeKind::ListItem, [0.; 2]).unwrap();
    graph
        .bake_node(
            source,
            &Tree {
                branches: [
                    (vec![2, 3], (0..LENGTH).map(pt).collect()),
                    (vec![5], vec![pt(40), pt(41)]),
                    (vec![8, 1], vec![]),
                ]
                .into(),
            },
        )
        .unwrap();
    graph
        .bake_node(
            index_wrap,
            &tree(
                &[
                    LENGTH as f64,
                    -(LENGTH as f64),
                    (LENGTH - 1) as f64,
                    -1.,
                    MAX_ITEMS as f64,
                    -(MAX_ITEMS as f64),
                ],
                &[3., -1.],
            ),
        )
        .unwrap();
    graph
        .bake_node(index_exact, &tree(&[(LENGTH - 1) as f64, 8193.], &[0.]))
        .unwrap();
    graph
        .bake_node(index_invalid, &tree(&[(MAX_ITEMS + 1) as f64], &[0.]))
        .unwrap();
    graph
        .node_mut(exact)
        .unwrap()
        .params
        .insert("wrap".into(), 0.);
    for (target, index) in [
        (wrap, index_wrap),
        (exact, index_exact),
        (invalid, index_invalid),
    ] {
        graph.connect(source, target, "list").unwrap();
        graph.connect(index, target, "index").unwrap();
    }
    let bytes = serde_json::to_vec(&Project::new("large typed ListItem branch", graph)).unwrap();
    let graph = decode_project(&bytes).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        result.outputs[&wrap],
        Ok(Tree {
            branches: [
                (
                    vec![2, 3],
                    vec![
                        pt(0),
                        pt(0),
                        pt(LENGTH - 1),
                        pt(LENGTH - 1),
                        pt(MAX_ITEMS % LENGTH),
                        pt(LENGTH - MAX_ITEMS % LENGTH)
                    ]
                ),
                (vec![5], vec![pt(41), pt(41)]),
                (vec![8, 1], vec![]),
            ]
            .into(),
        })
    );
    assert_eq!(
        result.outputs[&exact],
        Ok(Tree {
            branches: [
                (vec![2, 3], vec![pt(LENGTH - 1), pt(8193)]),
                (vec![5], vec![pt(40)]),
                (vec![8, 1], vec![]),
            ]
            .into(),
        })
    );
    assert!(result.outputs[&invalid].is_err());
}

#[test]
fn list_item_spec_can_address_both_ends_at_maximum_supported_length() {
    let index = &NodeKind::ListItem.spec().inputs[1];
    assert!(index.integer);
    assert_eq!(
        (index.min, index.max),
        (-(MAX_ITEMS as f64), MAX_ITEMS as f64)
    );
}
