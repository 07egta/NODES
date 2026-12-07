//! Independent row-major matrix contracts; no Transform or GPU dependencies.
use nodes::engine::Evaluator;
use nodes::math_nodes;
use nodes::model::{Graph, NodeKind, Value};
use nodes::node_access::{self, InputAccess};
use std::cell::Cell;

fn run(kind: NodeKind, inputs: &[&[f64]]) -> Result<Vec<f64>, String> {
    let values: Vec<Vec<_>> = inputs
        .iter()
        .map(|input| input.iter().copied().map(Value::Number).collect())
        .collect();
    let lists: Vec<_> = values.iter().map(Vec::as_slice).collect();
    math_nodes::run_list(kind, &lists, &|| false)?
        .iter()
        .map(Value::number)
        .collect()
}

fn close(actual: f64, expected: f64) {
    assert!(actual.is_finite());
    assert!(
        (actual - expected).abs() <= 1e-12 * expected.abs().max(1.0),
        "{actual} != {expected}"
    );
}

#[test]
fn rectangular_add_multiply_and_transpose_have_literal_row_major_oracles() {
    use NodeKind::*;
    let a = [1., 2., 3., 4., 5., 6.];
    let b = [-1., 4., 0., 2., 1., -3.];
    assert_eq!(
        run(MatrixAdd, &[&a, &b, &[2.], &[3.]]).unwrap(),
        vec![0., 6., 3., 6., 6., 3.]
    );
    let bt = [7., 8., 9., 10., 11., 12.];
    assert_eq!(
        run(MatrixMultiply, &[&a, &bt, &[2.], &[3.], &[2.]]).unwrap(),
        vec![58., 64., 139., 154.]
    );
    assert_eq!(
        run(MatrixTranspose, &[&a, &[2.], &[3.]]).unwrap(),
        vec![1., 4., 2., 5., 3., 6.]
    );
    assert_eq!(
        run(
            MatrixTranspose,
            &[&[1., 4., 2., 5., 3., 6.], &[3.], &[2.]]
        )
        .unwrap(),
        a
    );
}

#[test]
fn determinant_has_independent_signed_and_singular_oracles() {
    use NodeKind::MatrixDeterminant;
    for (a, n, expected) in [
        (vec![4., 7., 2., 6.], 2., 10.),
        (vec![0., 1., 1., 0.], 2., -1.),
        (vec![1., 2., 2., 4.], 2., 0.),
        (vec![0., 0., 3., 4.], 2., 0.),
        (vec![6., 1., 1., 4., -2., 5., 2., 8., 7.], 3., -306.),
        (vec![-7.], 1., -7.),
    ] {
        let value = run(MatrixDeterminant, &[&a, &[n]]).unwrap();
        assert_eq!(value.len(), 1);
        close(value[0], expected);
        if expected == 0.0 {
            assert_eq!(value[0], 0.0);
        }
    }
}

#[test]
fn determinant_preserves_representable_extreme_products() {
    use NodeKind::MatrixDeterminant;
    let a = [
        1e300, 0., 0., 0., 0., 1e300, 0., 0., 0., 0., 1e-300, 0., 0., 0., 0., 1e-300,
    ];
    close(run(MatrixDeterminant, &[&a, &[4.]]).unwrap()[0], 1.0);
    for x in [f64::from_bits(1), -f64::from_bits(1), f64::MAX] {
        assert_eq!(run(MatrixDeterminant, &[&[x], &[1.]]).unwrap(), vec![x]);
    }
    for x in [1e300, 1e-300] {
        assert!(run(MatrixDeterminant, &[&[x, 0., 0., x], &[2.]]).is_err());
    }
}

#[test]
fn inverse_and_solve_match_analytic_results() {
    use NodeKind::*;
    let a = [4., 7., 2., 6.];
    let inverse = run(MatrixInverse, &[&a, &[2.]]).unwrap();
    for (actual, expected) in inverse.into_iter().zip([0.6, -0.7, -0.2, 0.4]) {
        close(actual, expected);
    }
    let solution = run(
        LinearSolve,
        &[&[0., 2., 1., 3., 0., -1., 2., 1., 1.], &[1., 5., 4.], &[3.]],
    )
    .unwrap();
    for (actual, expected) in solution.into_iter().zip([2., -1., 3.]) {
        close(actual, expected);
    }
    for kind in [MatrixInverse, LinearSolve] {
        let singular = [1., 2., 2., 4.];
        let inputs: &[&[f64]] = if kind == MatrixInverse {
            &[&singular, &[2.]]
        } else {
            &[&singular, &[1., 2.], &[2.]]
        };
        assert!(run(kind, inputs).is_err());
    }
}

#[test]
fn malformed_shapes_dimensions_and_nonfinite_values_are_errors() {
    use NodeKind::*;
    let a = [1., 2., 3., 4., 5., 6.];
    assert!(run(MatrixAdd, &[&a, &[1.], &[2.], &[3.]]).is_err());
    assert!(run(MatrixAdd, &[&a, &a, &[3.], &[3.]]).is_err());
    assert!(run(MatrixMultiply, &[&a, &a, &[2.], &[2.], &[3.]]).is_err());
    assert!(run(MatrixTranspose, &[&a, &[3.], &[3.]]).is_err());
    assert!(run(MatrixInverse, &[&a, &[2.]]).is_err());
    assert!(run(MatrixDeterminant, &[&a, &[2.]]).is_err());
    assert!(run(LinearSolve, &[&[1., 0., 0., 1.], &[1.], &[2.]]).is_err());
    for size in [0., -1., 1.5, 33., f64::NAN, f64::INFINITY] {
        assert!(run(MatrixDeterminant, &[&[1.], &[size]]).is_err());
        assert!(run(MatrixInverse, &[&[1.], &[size]]).is_err());
    }
    assert!(run(MatrixAdd, &[&[], &[], &[1.], &[1.]]).is_err());
    assert!(run(MatrixAdd, &[&[f64::NAN], &[1.], &[1.], &[1.]]).is_err());
    assert!(run(MatrixAdd, &[&[f64::MAX], &[f64::MAX], &[1.], &[1.]]).is_err());
    assert!(run(MatrixDeterminant, &[&[f64::INFINITY], &[1.]]).is_err());
}

#[test]
fn new_matrix_nodes_check_cancellation_after_entry() {
    use NodeKind::*;
    let matrix = [Value::Number(1.), Value::Number(2.)];
    let rows = [Value::Number(2.)];
    let cols = [Value::Number(1.)];
    let count = Cell::new(0);
    let stop = || {
        count.set(count.get() + 1);
        count.get() == 2
    };
    assert!(
        math_nodes::run_list(MatrixAdd, &[&matrix, &matrix, &rows, &cols], &stop).is_err()
    );
    assert_eq!(count.get(), 2);
    count.set(0);
    let one = [Value::Number(1.)];
    assert!(math_nodes::run_list(MatrixDeterminant, &[&one, &one], &stop).is_err());
    assert_eq!(count.get(), 2);
}

#[test]
fn new_nodes_are_registered_and_evaluated_as_branch_lists() {
    use NodeKind::*;
    for (kind, name) in [
        (MatrixAdd, "matrix_add"),
        (MatrixDeterminant, "matrix_determinant"),
    ] {
        assert!(NodeKind::all().contains(&kind));
        assert!(NodeKind::library().contains(&kind));
        assert_eq!(serde_json::to_value(kind).unwrap(), name);
        assert_eq!(
            serde_json::from_value::<NodeKind>(serde_json::json!(name)).unwrap(),
            kind
        );
        assert!(node_access::uses_list_access(kind));
        assert_eq!(node_access::for_input(kind, 0), Some(InputAccess::List));
    }
    assert_eq!(
        node_access::for_input(MatrixAdd, 1),
        Some(InputAccess::List)
    );
    assert_eq!(
        node_access::for_input(MatrixAdd, 2),
        Some(InputAccess::FirstItem)
    );
    assert_eq!(
        node_access::for_input(MatrixDeterminant, 1),
        Some(InputAccess::FirstItem)
    );
    let mut graph = Graph::default();
    let a = graph.add(Script, [0., 0.]).unwrap();
    let b = graph.add(Script, [0., 100.]).unwrap();
    graph.node_mut(a).unwrap().script = "[4,7,2,6]".into();
    graph.node_mut(b).unwrap().script = "[2,0,7,5]".into();
    let sum = graph.add(MatrixAdd, [200., 0.]).unwrap();
    let det = graph.add(MatrixDeterminant, [200., 100.]).unwrap();
    graph.connect(a, sum, "a").unwrap();
    graph.connect(b, sum, "b").unwrap();
    graph.connect(a, det, "matrix").unwrap();
    graph.validate().unwrap();
    let result = Evaluator::default().evaluate(&graph, &|| false);
    let actual = &result.outputs[&sum].as_ref().unwrap().branches[&vec![0]];
    assert_eq!(actual, &[6., 7., 9., 11.].map(Value::Number));
    let actual = &result.outputs[&det].as_ref().unwrap().branches[&vec![0]];
    assert_eq!(actual.len(), 1);
    close(actual[0].number().unwrap(), 10.);
}
