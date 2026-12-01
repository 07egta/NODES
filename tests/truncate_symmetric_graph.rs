use nodes::{
    engine::Evaluator,
    gh_maths::run_list,
    model::{Graph, NodeKind, Tree, Value},
    persistence::{Project, decode_project},
};

fn vals(numbers: &[f64]) -> Vec<Value> {
    numbers.iter().copied().map(Value::Number).collect()
}

#[test]
fn saved_truncate_preserves_the_median_of_every_odd_branch() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let trim = graph.add(NodeKind::MathTruncate, [0.; 2]).unwrap();
    graph
        .bake_node(
            source,
            &Tree {
                branches: [
                    (vec![2, 3], vals(&[9., 3., 2., 1., 5.])),
                    (vec![4], vals(&[17.])),
                    (vec![7, 1], vals(&[-2., 0., -6.])),
                    (vec![9], vec![]),
                ]
                .into(),
            },
        )
        .unwrap();
    graph
        .node_mut(trim)
        .unwrap()
        .params
        .insert("factor".into(), 1.);
    graph.connect(source, trim, "values").unwrap();
    let bytes = serde_json::to_vec(&Project::new("symmetric trim", graph)).unwrap();
    let graph = decode_project(&bytes).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        result.outputs[&trim],
        Ok(Tree {
            branches: [
                (vec![2, 3], vals(&[3.])),
                (vec![4], vals(&[17.])),
                (vec![7, 1], vals(&[-2.])),
                (vec![9], vec![]),
            ]
            .into(),
        })
    );
}

#[test]
fn symmetric_trim_caps_pairs_not_individual_items() {
    let run = |values: &[f64], factor| {
        run_list(
            NodeKind::MathTruncate,
            &[&vals(values), &vals(&[factor])],
            &|| false,
        )
    };
    assert_eq!(run(&[1., 5., 3.], 1.), Ok(vals(&[3.])));
    assert_eq!(run(&[1.], 1.), Ok(vals(&[1.])));
    assert_eq!(run(&[1., 5., 3., 4., 2.], 0.4), Ok(vals(&[2., 3., 4.])));
    assert_eq!(run(&[], 1.), Ok(vec![]));
    assert!(run(&[1., 2.], 1.).is_err());
    assert!(run(&[1., 2., 3., 4.], 1.).is_err());
    assert!(run(&[1., 2., 3.], 1.01).is_err());
}
