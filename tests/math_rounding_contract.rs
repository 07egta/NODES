//! Independent scalar rounding and quantization compatibility fixtures.
use nodes::{
    engine::Evaluator,
    math_nodes,
    model::{Graph, NodeKind, Value},
    persistence::Project,
};

fn run(kind: NodeKind, input: &[f64]) -> Result<Vec<Value>, String> {
    let values: Vec<_> = input.iter().copied().map(Value::Number).collect();
    let refs: Vec<_> = values.iter().collect();
    math_nodes::run_item(kind, &refs, &|| false)
}

fn eval(kind: NodeKind, input: &[f64]) -> f64 {
    let output = run(kind, input).unwrap();
    assert_eq!(output.len(), 1);
    output[0].number().unwrap()
}

fn assert_bits(actual: f64, expected: f64) {
    assert_eq!(
        actual.to_bits(),
        expected.to_bits(),
        "{actual:?} != {expected:?}"
    );
}

fn next_up_positive(value: f64) -> f64 {
    f64::from_bits(value.to_bits() + 1)
}

fn next_down_positive(value: f64) -> f64 {
    f64::from_bits(value.to_bits() - 1)
}

#[test]
fn round_floor_ceiling_and_truncate_have_distinct_signed_contracts() {
    use NodeKind::*;
    let cases = [
        (0.5, 1.0, 0.0, 1.0, 0.0),
        (-0.5, -1.0, -1.0, -0.0, -0.0),
        (1.5, 2.0, 1.0, 2.0, 1.0),
        (-1.5, -2.0, -2.0, -1.0, -1.0),
        (next_down_positive(1.5), 1.0, 1.0, 2.0, 1.0),
        (next_up_positive(1.5), 2.0, 1.0, 2.0, 1.0),
        (-next_down_positive(1.5), -1.0, -2.0, -1.0, -1.0),
        (-next_up_positive(1.5), -2.0, -2.0, -1.0, -1.0),
    ];
    for (x, nearest, floor, ceiling, truncate) in cases {
        assert_bits(eval(Round, &[x]), nearest);
        assert_bits(eval(Floor, &[x]), floor);
        assert_bits(eval(Ceiling, &[x]), ceiling);
        assert_bits(eval(Truncate, &[x]), truncate);
    }
}

#[test]
fn rounding_preserves_signed_zero_and_large_integral_floats() {
    use NodeKind::*;
    for kind in [Round, Floor, Ceiling, Truncate] {
        assert_bits(eval(kind, &[-0.0]), -0.0);
        assert_bits(
            eval(kind, &[-0.25]),
            match kind {
                Round | Ceiling | Truncate => -0.0,
                Floor => -1.0,
                _ => unreachable!(),
            },
        );
        assert_bits(eval(kind, &[f64::MAX]), f64::MAX);
        assert_bits(eval(kind, &[-f64::MAX]), -f64::MAX);
        assert_bits(
            eval(kind, &[4_503_599_627_370_497.0]),
            4_503_599_627_370_497.0,
        );
    }
    assert!(run(Round, &[f64::NAN]).is_err());
    assert!(run(Floor, &[f64::INFINITY]).is_err());
    assert!(run(Ceiling, &[f64::NEG_INFINITY]).is_err());
    assert!(run(Truncate, &[f64::NAN]).is_err());
}

#[test]
fn round_to_multiple_uses_exact_midpoint_comparison_and_signed_ties() {
    use NodeKind::RoundToMultiple;
    assert_bits(eval(RoundToMultiple, &[1.25, 0.5]), 1.5);
    assert_bits(eval(RoundToMultiple, &[-1.25, 0.5]), -1.5);
    assert_bits(eval(RoundToMultiple, &[1.24, 0.5]), 1.0);
    assert_bits(eval(RoundToMultiple, &[-1.24, 0.5]), -1.0);
    assert_bits(eval(RoundToMultiple, &[0.125, 0.25]), 0.25);
    assert_bits(eval(RoundToMultiple, &[-0.125, 0.25]), -0.25);
    assert_bits(eval(RoundToMultiple, &[next_down_positive(1.25), 0.5]), 1.0);
    assert_bits(eval(RoundToMultiple, &[next_up_positive(1.25), 0.5]), 1.5);
}

#[test]
fn decimal_binary64_and_subnormal_quantization_are_not_epsilon_biased() {
    use NodeKind::RoundToMultiple;
    let decimal = eval(RoundToMultiple, &[0.3, 0.1]);
    assert_bits(decimal, 3.0_f64 * 0.1_f64);
    assert_ne!(decimal.to_bits(), 0.3_f64.to_bits());

    let tiny = f64::from_bits(1);
    assert_bits(eval(RoundToMultiple, &[3.0 * tiny, 2.0 * tiny]), 4.0 * tiny);
    assert_bits(eval(RoundToMultiple, &[5.0 * tiny, 3.0 * tiny]), 6.0 * tiny);
    assert_bits(
        eval(RoundToMultiple, &[-3.0 * tiny, 2.0 * tiny]),
        -4.0 * tiny,
    );
    assert_bits(eval(RoundToMultiple, &[5.0 * tiny, 5.0 * tiny]), 5.0 * tiny);
}

#[test]
fn quantization_handles_unresolvable_steps_and_rejects_invalid_or_overflowing_results() {
    use NodeKind::RoundToMultiple;
    let large = 1.0e300;
    assert_bits(eval(RoundToMultiple, &[large, 1.0]), large);
    assert_bits(
        eval(RoundToMultiple, &[f64::MAX, f64::MIN_POSITIVE]),
        f64::MAX,
    );
    assert_bits(eval(RoundToMultiple, &[-0.0, f64::MIN_POSITIVE]), -0.0);

    assert!(run(RoundToMultiple, &[1.0, 0.0]).is_err());
    assert!(run(RoundToMultiple, &[1.0, -0.5]).is_err());
    assert!(run(RoundToMultiple, &[1.0, f64::NAN]).is_err());
    assert!(run(RoundToMultiple, &[1.0, f64::INFINITY]).is_err());
    assert!(run(RoundToMultiple, &[f64::NAN, 1.0]).is_err());
    assert!(run(RoundToMultiple, &[f64::INFINITY, 1.0]).is_err());
    assert!(run(RoundToMultiple, &[f64::MAX, 0.6 * f64::MAX]).is_err());
}

#[test]
fn new_rounding_nodes_evaluate_and_survive_project_round_trip() {
    use NodeKind::*;
    let mut graph = Graph::default();
    let truncate = graph.add(Truncate, [0.0, 0.0]).unwrap();
    graph
        .node_mut(truncate)
        .unwrap()
        .params
        .insert("x".into(), -2.75);
    let quantize = graph.add(RoundToMultiple, [0.0, 0.0]).unwrap();
    graph
        .node_mut(quantize)
        .unwrap()
        .params
        .insert("x".into(), 0.3);
    graph
        .node_mut(quantize)
        .unwrap()
        .params
        .insert("step".into(), 0.1);
    graph.validate().unwrap();

    let project = Project::new("rounding contract", graph);
    let bytes = serde_json::to_vec(&project).unwrap();
    let loaded: Project = serde_json::from_slice(&bytes).unwrap();
    loaded.validate().unwrap();

    let evaluation = Evaluator::default().evaluate(&loaded.graph, &|| false);
    assert_bits(
        evaluation.outputs[&truncate].as_ref().unwrap().branches[&vec![0]][0]
            .number()
            .unwrap(),
        -2.0,
    );
    assert_bits(
        evaluation.outputs[&quantize].as_ref().unwrap().branches[&vec![0]][0]
            .number()
            .unwrap(),
        3.0 * 0.1,
    );
    for kind in [Truncate, RoundToMultiple] {
        let encoded = serde_json::to_string(&kind).unwrap();
        assert_eq!(serde_json::from_str::<NodeKind>(&encoded).unwrap(), kind);
    }
}
