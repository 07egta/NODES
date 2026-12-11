//! Numeric ingress and wire-boundary audit, independent of scalar-cast PR #1262.
//! Public GH1 types: GH_Number is double, GH_Integer is signed Int32.
//! GH2 IntegerConversions documents rounding, but not its midpoint rule.
//! Tests characterize NODES, not captured Rhino/Grasshopper execution.
use nodes::diagnostics::{InputCheck, InputIssue, inspect_failure_inputs};
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{DataType, Graph, NodeId, NodeKind, Value};
use nodes::parameters::{Unit, parse_numeric_input};

fn numbers(evaluation: &Evaluation, id: NodeId) -> Vec<f64> {
    let tree = evaluation.outputs[&id].as_ref().unwrap();
    assert_eq!(tree.branches.len(), 1);
    tree.branches
        .values()
        .flatten()
        .map(|value| value.number().unwrap())
        .collect()
}

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0.; 2]).unwrap()
}

#[test]
fn decimal_ingress_binary64_precision_boundaries() {
    // Expected bit patterns are literal IEEE 754 values, not a second call
    // to the parser under test. This is text ingress, not an Int32 cast.
    for (text, bits) in [
        ("0.1", 0x3fb9_9999_9999_999a_u64),
        ("1.0000000000000002", 0x3ff0_0000_0000_0001),
        ("9007199254740991", 0x433f_ffff_ffff_ffff),
        ("9007199254740992", 0x4340_0000_0000_0000),
        ("9007199254740993", 0x4340_0000_0000_0000),
        ("9007199254740994", 0x4340_0000_0000_0001),
        ("-9007199254740993", 0xc340_0000_0000_0000),
        ("-9007199254740994", 0xc340_0000_0000_0001),
        ("5e-324", 1),
        ("-5e-324", 0x8000_0000_0000_0001),
    ] {
        let actual = parse_numeric_input(text, Unit::Scalar).unwrap();
        assert_eq!(actual.to_bits(), bits, "{text}");
    }
    // The parser accepts underflow to signed zero without a loss diagnostic.
    // This is a documented baseline observation, not a desired GH policy.
    for (text, bits) in [("1e-400", 0_u64), ("-1e-400", 1_u64 << 63)] {
        let actual = parse_numeric_input(text, Unit::Scalar).unwrap();
        assert_eq!(actual.to_bits(), bits, "{text}");
    }
}

#[test]
fn nonfinite_ingress_is_rejected_before_it_can_become_a_number() {
    for text in ["NaN", "inf", "-inf", "1e309", "-1e309"] {
        assert!(parse_numeric_input(text, Unit::Scalar).is_err(), "{text}");
    }

    for input in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(Value::Number(input).number().is_err());
        let mut graph = Graph::default();
        let source = add(&mut graph, NodeKind::Number);
        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("value".into(), input);
        // A corrupt local parameter is refused at graph validation, not
        // converted to zero, clamped, or treated as an absent input.
        assert!(graph.validate().is_err());
        let evaluation = Evaluator::default().evaluate(&graph, &|| false);
        assert!(evaluation.outputs[&source].is_err());
    }
}

#[test]
fn numeric_accessor_is_bit_exact_not_a_geometry_or_integer_coercion() {
    for input in [
        -42.,
        -0.25,
        0.25,
        0.,
        -0.0,
        f64::from_bits(1),
        -f64::from_bits(1),
        9_007_199_254_740_994.,
        f64::MAX,
        -f64::MAX,
    ] {
        let value = Value::Number(input);
        assert_eq!(value.kind(), DataType::Number);
        assert_eq!(value.number().unwrap().to_bits(), input.to_bits());
    }
    // Declaration compatibility does not make arbitrary runtime values numeric.
    assert!(DataType::Number.accepts(DataType::Any));
    assert!(!DataType::Number.accepts(DataType::Point));
    assert!(Value::Point([1., 2., 3.]).number().is_err());
}

#[test]
fn mixed_fractional_wire_does_not_corrupt_a_parallel_number_consumer() {
    let mut graph = Graph::default();
    let panel = add(&mut graph, NodeKind::ParamNumberPanel);
    let integer = add(&mut graph, NodeKind::ParamInteger);
    let number = add(&mut graph, NodeKind::Number);
    graph.node_mut(panel).unwrap().params.extend([
        ("count".into(), 3.),
        ("v1".into(), -7.),
        ("v2".into(), -2.25),
        ("v3".into(), 1.75),
    ]);
    graph.connect(panel, integer, "value").unwrap();
    graph.connect(panel, number, "value").unwrap();
    graph.validate().unwrap();

    let evaluation = Evaluator::default().evaluate(&graph, &|| false);
    assert!(!evaluation.cancelled);
    assert_eq!(numbers(&evaluation, panel), vec![-7., -2.25, 1.75]);
    assert_eq!(numbers(&evaluation, number), vec![-7., -2.25, 1.75]);

    // #931 owns the metadata fix. On the pinned main the Integer input
    // explicitly requires integral values and rejects the entire mixed list.
    // Once that metadata is changed, demand the literal rounded result instead
    // of accidentally requiring the known legacy failure forever.
    if NodeKind::ParamInteger.spec().inputs[0].integer {
        assert!(evaluation.outputs[&integer].is_err());
        let inputs = inspect_failure_inputs(&graph, &evaluation, integer).unwrap();
        assert!(matches!(
            inputs[0].check,
            InputCheck::Issue {
                index: Some(1),
                issue: InputIssue::NonInteger(-2.25),
                ..
            }
        ));
    } else {
        assert_eq!(numbers(&evaluation, integer), vec![-7., -2., 2.]);
    }
}

#[test]
fn exact_int32_values_can_be_refused_by_narrower_number_port() {
    // These two integers are exactly representable in GH_Number / binary64.
    // NODES Number is also a bounded control; its input range is only +/-1e6.
    // Compare that port with an untyped reroute to separate range and cast.
    for input in [-2_147_483_648., 2_147_483_647.] {
        let mut graph = Graph::default();
        let integer = add(&mut graph, NodeKind::ParamInteger);
        let number = add(&mut graph, NodeKind::Number);
        let relay = add(&mut graph, NodeKind::Reroute);
        graph
            .node_mut(integer)
            .unwrap()
            .params
            .insert("value".into(), input);
        graph.connect(integer, number, "value").unwrap();
        graph.connect(integer, relay, "value").unwrap();
        graph.validate().unwrap();

        let evaluation = Evaluator::default().evaluate(&graph, &|| false);
        assert_eq!(numbers(&evaluation, integer), vec![input]);
        assert_eq!(numbers(&evaluation, relay), vec![input]);
        assert!(evaluation.outputs[&number].is_err());
        let inputs = inspect_failure_inputs(&graph, &evaluation, number).unwrap();
        assert!(matches!(
            inputs[0].check,
            InputCheck::Issue {
                issue: InputIssue::OutOfRange {
                    value,
                    min: -1e6,
                    max: 1e6,
                },
                ..
            } if value.to_bits() == input.to_bits()
        ));
    }
}
