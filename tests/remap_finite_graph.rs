use nodes::{
    engine::Evaluator,
    gh_nodes::run_list,
    model::{Graph, NodeKind, Tree, Value},
    persistence::{Project, decode_project},
};

fn numbers(xs: &[f64]) -> Vec<Value> {
    xs.iter().copied().map(Value::Number).collect()
}

#[test]
fn remap_recovers_finite_extreme_range_after_save_reload() {
    let max = f64::MAX;
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let remap = graph.add(NodeKind::Remap, [0.; 2]).unwrap();
    let numerical = Tree {
        branches: [
            (vec![2, 3], numbers(&[0., max / 2., -max / 2., -max, max])),
            (vec![4], numbers(&[6., 7., 8.])),
            (vec![6, 0], numbers(&[99.])),
            (vec![9], vec![]),
        ]
        .into(),
    };
    graph.bake_node(source, &numerical).unwrap();
    graph.connect(source, remap, "values").unwrap();
    let bytes = serde_json::to_vec(&Project::new("remap finite ranges", graph)).unwrap();
    let graph = decode_project(&bytes).unwrap().graph;
    let actual = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        actual.outputs[&remap],
        Ok(Tree {
            branches: [
                (vec![2, 3], numbers(&[0.5, 0.75, 0.25, 0., 1.])),
                (vec![4], numbers(&[0., 0.5, 1.])),
                (vec![6, 0], numbers(&[0.5])),
                (vec![9], vec![]),
            ]
            .into(),
        }),
    );
}

#[test]
fn remap_extreme_midpoint_neither_collapses_nor_clears_another_range() {
    let max = f64::MAX;
    let a = numbers(&[-max, 0., max]);
    let b = numbers(&[5., 6., 7.]);
    let off = numbers(&[0.]);
    let on = numbers(&[1.]);
    let run = |values| {
        run_list(
            NodeKind::Remap,
            &[values, &off, &on, &off, &off, &on, &off],
            &|| false,
        )
    };
    assert_eq!(run(&a), Ok(numbers(&[0., 0.5, 1.])));
    assert_eq!(run(&b), Ok(numbers(&[0., 0.5, 1.])));
    assert_eq!(run(&[]), Ok(vec![]));
}

#[test]
fn remap_keeps_reversed_range_and_clamping() {
    let max = f64::MAX;
    let values = numbers(&[max, max / 2., 0., -max / 2., -max]);
    let off = numbers(&[0.]);
    let on = numbers(&[1.]);
    let hi = numbers(&[max]);
    let lo = numbers(&[-max / 2.]);
    let run = |clamp: &[Value]| {
        run_list(
            NodeKind::Remap,
            &[&values, &off, &on, &on, &hi, &lo, clamp],
            &|| false,
        )
    };
    let expect = [0., 1. / 3., 2. / 3., 1., 4. / 3.];
    for (clamp, want) in [(&off, expect), (&on, [0., 1. / 3., 2. / 3., 1., 1.])] {
        let got = run(clamp).unwrap();
        assert_eq!(got.len(), want.len());
        for (g, want) in got.iter().zip(want) {
            assert!((g.number().unwrap() - want).abs() <= f64::EPSILON);
        }
    }
}
