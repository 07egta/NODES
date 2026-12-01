use nodes::{
    engine::Evaluator,
    gh_gaps2::run_item,
    model::{Graph, NodeKind, Tree, Value},
    persistence::{Project, decode_project},
};

fn vals(numbers: &[f64]) -> Vec<Value> {
    numbers.iter().copied().map(Value::Number).collect()
}
fn input(first: &[f64], second: &[f64]) -> Tree {
    Tree {
        branches: [
            (vec![2, 3], vals(first)),
            (vec![5], vals(second)),
            (vec![8, 1], vec![]),
        ]
        .into(),
    }
}

#[test]
fn saved_integer_quotient_truncates_before_rounding_across_an_integer() {
    let a = 1_f64.next_down();
    let b = 1. / 3.;
    let mut graph = Graph::default();
    let left = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let right = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let quotient = graph.add(NodeKind::MathIntDivide, [0.; 2]).unwrap();
    graph
        .bake_node(left, &input(&[a, -a, a, -a], &[1., 9., -7.]))
        .unwrap();
    graph
        .bake_node(right, &input(&[b, b, -b, -b], &[b, 3., 2.]))
        .unwrap();
    graph.connect(left, quotient, "a").unwrap();
    graph.connect(right, quotient, "b").unwrap();
    let bytes = serde_json::to_vec(&Project::new("exact integer quotient", graph)).unwrap();
    let graph = decode_project(&bytes).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        result.outputs[&quotient],
        Ok(input(&[2., -2., -2., 2.], &[3., 3., -3.]))
    );
}

#[test]
fn integer_quotient_leaves_exact_integer_and_rejects_zero_denominator() {
    let divide = |x, y| {
        run_item(
            NodeKind::MathIntDivide,
            &[&Value::Number(x), &Value::Number(y)],
            &|| false,
        )
    };
    let a = 1_f64.next_down();
    let b = 1. / 3.;
    assert_eq!(divide(a, b), Ok(vals(&[2.])));
    assert_eq!(divide(-a, b), Ok(vals(&[-2.])));
    assert_eq!(divide(1., b), Ok(vals(&[3.])));
    assert_eq!(divide(3., 0.75), Ok(vals(&[4.])));
    assert_eq!(divide(5.5, 2.), Ok(vals(&[2.])));
    assert_eq!(
        divide(2_f64.powi(53) - 1., 1.),
        Ok(vals(&[2_f64.powi(53) - 1.]))
    );
    assert!(
        divide(-0.5, 4.).unwrap()[0]
            .number()
            .unwrap()
            .is_sign_negative()
    );
    assert!(divide(1., 0.).is_err());
    assert!(divide(1., -0.).is_err());
}
