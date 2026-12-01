//! Independent numeric answers for representable spreads and extreme products.
use nodes::{
    math_nodes,
    model::{NodeKind, Value},
};

fn aggregate(kind: NodeKind, input: &[f64]) -> Result<f64, String> {
    let values: Vec<Value> = input.iter().copied().map(Value::Number).collect();
    let output = math_nodes::run_list(kind, &[&values], &|| false)?;
    output.first().ok_or("Expected one aggregate")?.number()
}
fn relative(actual: f64, expected: f64, tolerance: f64) {
    assert!(actual.is_finite());
    if expected == 0.0 {
        assert_eq!(actual, expected);
    } else {
        assert!(
            (actual / expected - 1.0).abs() <= tolerance,
            "{actual:e} != {expected:e}"
        );
    }
}

#[test]
fn population_variance_retains_small_spread_after_large_translation() {
    // For two numbers separated by 2, population variance is exactly 1.
    for input in [[0.0, 2.0], [1e16, 1e16 + 2.0], [-1e16, -1e16 + 2.0]] {
        relative(aggregate(NodeKind::Variance, &input).unwrap(), 1.0, 2e-15);
        relative(
            aggregate(NodeKind::StdDeviation, &input).unwrap(),
            1.0,
            2e-15,
        );
    }
    relative(
        aggregate(NodeKind::Variance, &[1e12, 1e12 + 1.0]).unwrap(),
        0.25,
        2e-15,
    );
    // Invariance under an exactly representable binary translation.
    let shifted = [-2.0, -1.0, 0.0, 1.0, 2.0].map(|x| x + 2.0_f64.powi(40));
    relative(aggregate(NodeKind::Variance, &shifted).unwrap(), 2.0, 2e-15);
    assert_eq!(aggregate(NodeKind::Variance, &[1e308; 3]).unwrap(), 0.0);
}

#[test]
fn population_spread_handles_opposite_extrema_without_intermediate_overflow() {
    relative(
        aggregate(NodeKind::StdDeviation, &[-f64::MAX, f64::MAX]).unwrap(),
        f64::MAX,
        2e-15,
    );
    relative(
        aggregate(NodeKind::Variance, &[-1e154, 1e154]).unwrap(),
        1e308,
        2e-15,
    );
    relative(
        aggregate(NodeKind::StdDeviation, &[-1e200, 1e200]).unwrap(),
        1e200,
        2e-15,
    );
    assert!(aggregate(NodeKind::Variance, &[-1e200, 1e200]).is_err());
    assert!(aggregate(NodeKind::Variance, &[f64::NAN]).is_err());
    assert!(aggregate(NodeKind::StdDeviation, &[f64::INFINITY]).is_err());
}

#[test]
fn products_recover_from_extreme_intermediate_exponents_in_any_order() {
    for (a, b, expected) in [(1e-200, 1e200, 1e-200), (1e200, 1e-200, 1e200)] {
        for input in [[a, a, b], [a, b, a], [b, a, a]] {
            relative(
                aggregate(NodeKind::Product, &input).unwrap(),
                expected,
                2e-15,
            );
        }
    }
    // Powers of two have an exact mantissa and an exact expected product.
    let large = 2.0_f64.powi(1000);
    let small = 2.0_f64.powi(-1000);
    assert_eq!(
        aggregate(NodeKind::Product, &[large, large, small, small]).unwrap(),
        1.0
    );
    assert_eq!(
        aggregate(NodeKind::Product, &[-large, small]).unwrap(),
        -1.0
    );
    assert_eq!(aggregate(NodeKind::Product, &[]).unwrap(), 1.0);
}

#[test]
fn products_preserve_subnormal_inputs_and_outputs() {
    let tiny = f64::from_bits(1);
    assert_eq!(aggregate(NodeKind::Product, &[tiny]).unwrap().to_bits(), 1);
    assert_eq!(
        aggregate(NodeKind::Product, &[tiny, 2.0])
            .unwrap()
            .to_bits(),
        2
    );
    assert_eq!(
        aggregate(NodeKind::Product, &[tiny, 1.5])
            .unwrap()
            .to_bits(),
        2
    );
    assert_eq!(
        aggregate(NodeKind::Product, &[tiny, 0.75])
            .unwrap()
            .to_bits(),
        1
    );
    assert_eq!(
        aggregate(NodeKind::Product, &[f64::MIN_POSITIVE, 0.5])
            .unwrap()
            .to_bits(),
        1_u64 << 51
    );
    assert_eq!(
        aggregate(NodeKind::Product, &[f64::MAX, 1.0]).unwrap(),
        f64::MAX
    );
    // An intermediate below all f64 values can return to a normal result later.
    relative(
        aggregate(NodeKind::Product, &[tiny, tiny, f64::MAX, f64::MAX]).unwrap(),
        2.0_f64.powi(-100) * (1.0 - f64::EPSILON),
        3e-15,
    );
}

#[test]
fn products_report_true_range_loss_but_zero_factors_are_exact() {
    let tiny = f64::from_bits(1);
    assert!(aggregate(NodeKind::Product, &[f64::MAX, 2.0]).is_err());
    assert!(aggregate(NodeKind::Product, &[tiny, 0.5]).is_err());
    assert!(aggregate(NodeKind::Product, &[tiny, tiny]).is_err());
    assert_eq!(
        aggregate(NodeKind::Product, &[f64::MAX, f64::MAX, 0.0]).unwrap(),
        0.0
    );
    assert_eq!(
        aggregate(NodeKind::Product, &[tiny, tiny, 0.0]).unwrap(),
        0.0
    );
    assert!(
        aggregate(NodeKind::Product, &[-0.0, 2.0])
            .unwrap()
            .is_sign_negative()
    );
    assert!(aggregate(NodeKind::Product, &[0.0, f64::NAN]).is_err());
    assert!(aggregate(NodeKind::Product, &[f64::INFINITY, 0.0]).is_err());
}

#[test]
fn precision_aggregations_are_cancellable_and_keep_existing_empty_semantics() {
    for kind in [
        NodeKind::Product,
        NodeKind::Variance,
        NodeKind::StdDeviation,
    ] {
        let values = [Value::Number(1.0), Value::Number(2.0)];
        assert!(math_nodes::run_list(kind, &[&values], &|| true).is_err());
    }
    for kind in [NodeKind::Variance, NodeKind::StdDeviation] {
        assert!(
            math_nodes::run_list(kind, &[&[]], &|| false)
                .unwrap()
                .is_empty()
        );
    }
}

// Regression: integer division truncates the exact quotient, not a value rounded up to an integer.
mod integer_quotient_graph {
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
}
