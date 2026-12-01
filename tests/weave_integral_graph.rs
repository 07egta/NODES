use nodes::{
    engine::Evaluator,
    gh_sets::run_list,
    model::{Graph, NodeKind, Tree, Value},
    persistence::{Project, decode_project},
};

fn vals(numbers: &[f64]) -> Vec<Value> {
    numbers.iter().copied().map(Value::Number).collect()
}

fn mask(first: &[f64]) -> Tree {
    Tree {
        branches: [
            (vec![2, 3], vals(first)),
            (vec![4], vals(&[1., -0.])),
            (vec![8, 1], vals(&[1.])),
        ]
        .into(),
    }
}

#[test]
fn saved_weave_refuses_fractional_selectors_and_keeps_valid_typed_paths() {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Point, [0.; 2]).unwrap();
    let b = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let valid = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let invalid = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let good_weave = graph.add(NodeKind::SetWeave, [0.; 2]).unwrap();
    let bad_weave = graph.add(NodeKind::SetWeave, [0.; 2]).unwrap();
    let typed_points = [Value::Point([1., 2., 3.]), Value::Point([4., 5., 6.])];
    graph
        .bake_node(
            a,
            &Tree {
                branches: [
                    (vec![2, 3], typed_points.to_vec()),
                    (vec![4], vec![typed_points[0].clone()]),
                    (vec![8, 1], vec![]),
                ]
                .into(),
            },
        )
        .unwrap();
    graph
        .bake_node(
            b,
            &Tree {
                branches: [
                    (vec![2, 3], vals(&[10., 20.])),
                    (vec![4], vals(&[11.])),
                    (vec![8, 1], vec![]),
                ]
                .into(),
            },
        )
        .unwrap();
    graph.bake_node(valid, &mask(&[0., 1.])).unwrap();
    graph.bake_node(invalid, &mask(&[-0.25, 1.25])).unwrap();
    for (weave, selector) in [(good_weave, valid), (bad_weave, invalid)] {
        graph.connect(selector, weave, "pattern").unwrap();
        graph.connect(a, weave, "a").unwrap();
        graph.connect(b, weave, "b").unwrap();
    }
    let bytes = serde_json::to_vec(&Project::new("weave selectors 0 or 1", graph)).unwrap();
    let graph = decode_project(&bytes).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        result.outputs[&good_weave],
        Ok(Tree {
            branches: [
                (
                    vec![2, 3],
                    vec![
                        typed_points[0].clone(),
                        Value::Number(10.),
                        typed_points[1].clone(),
                        Value::Number(20.),
                    ]
                ),
                (vec![4], vec![Value::Number(11.), typed_points[0].clone()]),
                (vec![8, 1], vec![]),
            ]
            .into(),
        })
    );
    let error = result.outputs[&bad_weave].as_ref().unwrap_err();
    assert!(
        error.contains("枝 {2;3}") && error.contains("0（A）か 1（B）"),
        "{error}"
    );
}

#[test]
fn weave_never_rounds_fractional_indices_even_if_unused() {
    let a = vals(&[11.]);
    let b = vals(&[22.]);
    let run = |pattern: &[f64]| run_list(NodeKind::SetWeave, &[&vals(pattern), &a, &b], &|| false);
    for invalid in [
        -0.25,
        f64::from_bits(1),
        0.25,
        0.75,
        1.25,
        f64::NAN,
        f64::INFINITY,
    ] {
        assert!(run(&[0., 1., invalid]).is_err(), "{invalid}");
    }
    assert_eq!(run(&[-0., 1.]), Ok(vals(&[11., 22.])));
    assert_eq!(run(&[1., 0.]), Ok(vals(&[22., 11.])));
}
