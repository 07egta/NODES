use nodes::{
    engine::Evaluator,
    gh_gaps, math_nodes,
    model::{Graph, NodeKind, Tree, Value},
};

fn graph_binary(kind: NodeKind, a: f64, b: f64) -> Result<f64, String> {
    let mut graph = Graph::default();
    let left = graph.add(NodeKind::Number, [0.0, 0.0])?;
    let right = graph.add(NodeKind::Number, [0.0, 0.0])?;
    let operation = graph.add(kind, [240.0, 0.0])?;
    graph.bake_node(left, &Tree::single(Value::Number(a)))?;
    graph.bake_node(right, &Tree::single(Value::Number(b)))?;

    let (left_key, right_key) = if kind == NodeKind::Power {
        ("base", "exponent")
    } else {
        ("a", "b")
    };
    graph.connect(left, operation, left_key)?;
    graph.connect(right, operation, right_key)?;

    let evaluated = Evaluator::default().evaluate(&graph, &|| false);
    let output = evaluated
        .outputs
        .get(&operation)
        .ok_or_else(|| "operator output is missing".to_owned())?;
    let tree = output.as_ref().map_err(Clone::clone)?;
    let item = tree
        .branches
        .values()
        .flat_map(|branch| branch.iter())
        .next()
        .ok_or_else(|| "operator produced no numeric item".to_owned())?;
    item.number()
}

fn one_number(result: Result<Vec<Value>, String>) -> Result<f64, String> {
    result?
        .first()
        .ok_or_else(|| "numeric node produced no output".to_owned())?
        .number()
}

fn gh_scalar(kind: NodeKind, inputs: &[f64]) -> Result<f64, String> {
    let values = inputs
        .iter()
        .copied()
        .map(Value::Number)
        .collect::<Vec<_>>();
    let args = values.iter().collect::<Vec<_>>();
    one_number(gh_gaps::run_item(kind, &args, &|| false))
}

fn math_scalar(kind: NodeKind, inputs: &[f64]) -> Result<f64, String> {
    let values = inputs
        .iter()
        .copied()
        .map(Value::Number)
        .collect::<Vec<_>>();
    let args = values.iter().collect::<Vec<_>>();
    one_number(math_nodes::run_item(kind, &args, &|| false))
}

fn close(actual: f64, expected: f64) {
    let tolerance = expected.abs().max(1.0) * 1e-12;
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} != {expected}"
    );
}

#[test]
fn arithmetic_operators_match_their_scalar_equations() {
    use NodeKind::*;

    assert_eq!(graph_binary(Add, 2.0, 3.0).unwrap(), 5.0);
    assert_eq!(graph_binary(Subtract, 2.0, 3.0).unwrap(), -1.0);
    assert_eq!(graph_binary(Multiply, -2.0, 3.0).unwrap(), -6.0);
    assert_eq!(graph_binary(Divide, -7.0, 2.0).unwrap(), -3.5);
    assert_eq!(graph_binary(Power, -2.0, 3.0).unwrap(), -8.0);
    assert_eq!(graph_binary(Power, 2.0, -3.0).unwrap(), 0.125);

    // IEEE-754 underflow to zero is a representable result, not an overflow
    // fallback. It must not be replaced by a fabricated nonzero value.
    assert_eq!(
        graph_binary(Multiply, f64::MIN_POSITIVE, f64::MIN_POSITIVE).unwrap(),
        0.0
    );
}

#[test]
fn modulo_sign_quadrants_preserve_the_current_euclidean_contract() {
    use NodeKind::Modulo;

    for (a, b, expected) in [
        (-5.5, 2.0, 0.5),
        (5.5, -2.0, 1.5),
        (-5.5, -2.0, 0.5),
        (5.5, 2.0, 1.5),
    ] {
        let remainder = graph_binary(Modulo, a, b).unwrap();
        close(remainder, expected);
        assert!(remainder >= 0.0 && remainder < b.abs());
        close((a - remainder) / b, ((a - remainder) / b).round());
    }
}

#[test]
fn binary_operators_reject_zero_non_finite_inputs_and_overflow() {
    use NodeKind::*;

    for zero in [0.0, -0.0] {
        assert!(graph_binary(Divide, 1.0, zero).is_err());
        assert!(graph_binary(Modulo, 1.0, zero).is_err());
    }

    for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for kind in [Add, Subtract, Multiply, Divide, Power, Modulo] {
            assert!(
                graph_binary(kind, invalid, 1.0).is_err(),
                "{kind:?} accepted left operand {invalid}"
            );
            assert!(
                graph_binary(kind, 1.0, invalid).is_err(),
                "{kind:?} accepted right operand {invalid}"
            );
        }
    }

    assert!(graph_binary(Add, f64::MAX, f64::MAX).is_err());
    assert!(graph_binary(Subtract, f64::MAX, -f64::MAX).is_err());
    assert!(graph_binary(Multiply, f64::MAX, 2.0).is_err());
    assert!(graph_binary(Divide, f64::MAX, f64::MIN_POSITIVE).is_err());
    assert!(graph_binary(Power, 1e308, 2.0).is_err());
    assert!(graph_binary(Power, -2.0, 0.5).is_err());
    assert!(graph_binary(Power, 0.0, -1.0).is_err());
}

#[test]
fn square_root_and_log_nodes_cover_positive_subnormal_inputs() {
    use NodeKind::*;

    let smallest_positive = f64::from_bits(1);
    assert_eq!(gh_scalar(MathSquareRoot, &[4.0]).unwrap(), 2.0);
    assert!(gh_scalar(MathSquareRoot, &[f64::MAX]).unwrap().is_finite());
    assert!(gh_scalar(MathSquareRoot, &[-1.0]).is_err());
    assert!(
        gh_scalar(MathSquareRoot, &[-0.0])
            .unwrap()
            .is_sign_negative()
    );

    let ln = gh_scalar(MathLn, &[smallest_positive]).unwrap();
    let log10 = gh_scalar(MathLog10, &[smallest_positive]).unwrap();
    assert!(ln.is_finite() && ln < 0.0);
    assert!(log10.is_finite() && log10 < 0.0);
    assert_eq!(gh_scalar(MathLn, &[1.0]).unwrap(), 0.0);
    assert_eq!(gh_scalar(MathLog10, &[10.0]).unwrap(), 1.0);
    assert!(gh_scalar(MathLn, &[0.0]).is_err());
    assert!(gh_scalar(MathLn, &[-1.0]).is_err());
    assert!(gh_scalar(MathLog10, &[0.0]).is_err());
    assert!(gh_scalar(MathLog10, &[-1.0]).is_err());

    assert_eq!(gh_gaps::spec(MathLn).unwrap().inputs[0].min, 0.0);
    assert_eq!(gh_gaps::spec(MathLog10).unwrap().inputs[0].min, 0.0);

    assert!(gh_scalar(MathSquare, &[f64::MAX]).is_err());
    assert!(gh_scalar(MathCube, &[1e200]).is_err());
    close(gh_scalar(MathCubeRoot, &[-8.0]).unwrap(), -2.0);
}

#[test]
fn nth_root_and_arbitrary_base_logarithm_validate_the_real_domain() {
    use NodeKind::*;

    close(math_scalar(Root, &[-27.0, 3.0]).unwrap(), -3.0);
    assert!(math_scalar(Root, &[-16.0, 2.0]).is_err());
    assert!(math_scalar(Root, &[8.0, 0.0]).is_err());
    assert!(math_scalar(Root, &[8.0, 2.5]).is_err());

    close(math_scalar(Logarithm, &[8.0, 0.5]).unwrap(), -3.0);
    close(math_scalar(Logarithm, &[1e-24, 1e-12]).unwrap(), 2.0);
    assert!(math_scalar(Logarithm, &[0.0, 2.0]).is_err());
    assert!(math_scalar(Logarithm, &[-1.0, 2.0]).is_err());
    assert!(math_scalar(Logarithm, &[2.0, 0.0]).is_err());
    assert!(math_scalar(Logarithm, &[2.0, -2.0]).is_err());
    assert!(math_scalar(Logarithm, &[2.0, 1.0]).is_err());
    assert_eq!(math_nodes::spec(Logarithm).unwrap().inputs[1].min, 0.0);
}

#[test]
fn unary_math_nodes_reject_nan_and_infinity_inputs() {
    use NodeKind::*;

    for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for kind in [MathSquareRoot, MathLn, MathLog10] {
            assert!(gh_scalar(kind, &[invalid]).is_err());
        }
        assert!(math_scalar(Root, &[invalid, 3.0]).is_err());
        assert!(math_scalar(Root, &[8.0, invalid]).is_err());
        assert!(math_scalar(Logarithm, &[invalid, 2.0]).is_err());
        assert!(math_scalar(Logarithm, &[2.0, invalid]).is_err());
    }
}
