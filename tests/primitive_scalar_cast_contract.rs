//! Literal scalar conversion expectations, not a captured Grasshopper run.
use nodes::engine::Evaluator;
use nodes::gh_params_mesh::run_item;
use nodes::model::{Graph, NodeKind, Tree, Value};

fn cast(kind: NodeKind, value: &Value) -> Result<Vec<Value>, String> {
    run_item(kind, &[value], &|| false)
}

#[test]
fn integer_rounding_and_negative_values() {
    // Nearest integer is documented; exact ties use the existing NODES rule.
    for (input, expected) in [
        (2.49, 2.),
        (2.51, 3.),
        (-2.49, -2.),
        (-2.51, -3.),
        (0.5, 1.),
        (-0.5, -1.),
        (2.5, 3.),
        (-2.5, -3.),
        (3.5, 4.),
        (-3.5, -4.),
        (0.49, 0.),
        (-0.49, 0.),
        (0., 0.),
        (-0.0, 0.),
    ] {
        let values = cast(NodeKind::ParamInteger, &Value::Number(input)).unwrap();
        assert_eq!(values, vec![Value::Number(expected)], "input {input}");
        if expected == 0. {
            assert_eq!(values[0].number().unwrap().to_bits(), 0);
        }
    }
}

#[test]
fn integer_range_is_checked_after_rounding() {
    for (input, expected) in [
        (2_147_483_647., 2_147_483_647.),
        (2_147_483_647.25, 2_147_483_647.),
        (-2_147_483_648., -2_147_483_648.),
        (-2_147_483_648.25, -2_147_483_648.),
    ] {
        assert_eq!(
            cast(NodeKind::ParamInteger, &Value::Number(input)).unwrap(),
            vec![Value::Number(expected)]
        );
    }
    for input in [
        2_147_483_647.5,
        2_147_483_648.,
        -2_147_483_648.5,
        -2_147_483_649.,
        1e12,
        -1e12,
        f64::MAX,
        -f64::MAX,
    ] {
        let error = cast(NodeKind::ParamInteger, &Value::Number(input)).unwrap_err();
        assert!(error.contains("32ビット"), "{input}: {error}");
    }
}

#[test]
fn boolean_numeric_encoding_and_legacy_near_zero_policy() {
    for (input, expected) in [
        (0., 0.),
        (-0.0, 0.),
        (1., 1.),
        (-1., 1.),
        (0.25, 1.),
        (-0.25, 1.),
        (42., 1.),
        (-42., 1.),
        // GH2 documents near-zero but not the precise threshold here.
        // These two expectations deliberately describe NODES only.
        (f64::from_bits(1), 1.),
        (-f64::from_bits(1), 1.),
    ] {
        let values = cast(NodeKind::ParamBoolean, &Value::Number(input)).unwrap();
        assert_eq!(values, vec![Value::Number(expected)], "input {input}");
        assert_eq!(values[0].number().unwrap().to_bits(), expected.to_bits());
    }
}

#[test]
fn unconvertible_scalar_inputs_are_errors_not_zero() {
    for kind in [NodeKind::ParamInteger, NodeKind::ParamBoolean] {
        for value in [
            Value::Number(f64::NAN),
            Value::Number(f64::INFINITY),
            Value::Number(f64::NEG_INFINITY),
            Value::Point([0.; 3]),
        ] {
            assert!(cast(kind, &value).is_err(), "{kind:?} {value:?}");
        }
        assert!(run_item(kind, &[], &|| false).is_err(), "{kind:?}");
    }
}

#[test]
fn real_wires_keep_integer_and_boolean_numeric_encodings() {
    for (input, truth) in [(-42., 1.), (0., 0.), (42., 1.)] {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let integer = graph.add(NodeKind::ParamInteger, [0.; 2]).unwrap();
        let boolean = graph.add(NodeKind::ParamBoolean, [0.; 2]).unwrap();
        let boolean_integer = graph.add(NodeKind::ParamInteger, [0.; 2]).unwrap();
        let number = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("value".into(), input);
        graph.connect(source, integer, "value").unwrap();
        graph.connect(integer, boolean, "value").unwrap();
        graph.connect(boolean, boolean_integer, "value").unwrap();
        graph.connect(boolean_integer, number, "value").unwrap();
        let result = Evaluator::default().evaluate(&graph, &|| false);
        for (node, expected) in [
            (integer, input),
            (boolean, truth),
            (boolean_integer, truth),
            (number, truth),
        ] {
            assert_eq!(
                result.outputs[&node].as_ref().unwrap(),
                &Tree::single(Value::Number(expected))
            );
        }
    }
}

#[test]
fn integer_overflow_cannot_reach_a_boolean_consumer() {
    let mut graph = Graph::default();
    let integer = graph.add(NodeKind::ParamInteger, [0.; 2]).unwrap();
    let boolean = graph.add(NodeKind::ParamBoolean, [0.; 2]).unwrap();
    graph.connect(integer, boolean, "value").unwrap();
    graph
        .node_mut(integer)
        .unwrap()
        .params
        .insert("value".into(), 2_147_483_648.);
    let result = Evaluator::default().evaluate(&graph, &|| false);
    // The stored value is outside the declared Int32 input range, so it is
    // rejected before the cast; either message names the 32-bit limit.
    let error = result.outputs[&integer].as_ref().unwrap_err();
    assert!(
        error.contains("32ビット") || error.contains("2147483647"),
        "{error}"
    );
    assert!(result.outputs[&boolean].is_err());
}
