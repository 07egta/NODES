//! Expression graph regressions: edits and input changes must not reuse old values.
use nodes::engine::Evaluator;
use nodes::expr::{MAX_EXPR_DEPTH, parse};
use nodes::model::{Graph, NodeId, NodeKind, Value};

fn value(evaluator: &mut Evaluator, graph: &Graph, id: NodeId) -> Result<f64, String> {
    let evaluation = evaluator.evaluate(graph, &|| false);
    assert!(!evaluation.cancelled);
    let tree = evaluation.outputs[&id].as_ref().map_err(Clone::clone)?;
    tree.branches[&vec![0]][0].number()
}

#[test]
fn expression_reacts_to_variable_and_source_changes_in_the_same_evaluator() {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Expression, [0.; 2]).unwrap();
    let mut evaluator = Evaluator::default();

    for (source, x, y) in [
        ("x/y", 8., 2.),
        ("x/y", 8., 4.),
        ("x/y", 8., 0.),
        ("x/y", 8., 1.),
        ("x*y", 8., 1.),
        ("x*y", 8., 2.),
        ("x/y", 8., 2.),
        ("atan2(x,-1)", -0., 0.),
        ("atan2(x,-1)", 0., 0.),
        ("ｘ＋ｙ", 8., 2.),
    ] {
        let node = graph.node_mut(id).unwrap();
        node.script = source.into();
        node.params.insert("x".into(), x);
        node.params.insert("y".into(), y);
        let actual = value(&mut evaluator, &graph, id);
        let expected = parse(source).unwrap().eval([x, y, 0., 0.]);
        match (actual, expected) {
            (Ok(actual), Ok(expected)) => assert_eq!(actual.to_bits(), expected.to_bits()),
            (Err(actual), Err(expected)) => {
                assert!(actual.ends_with(expected.as_str()), "{actual}");
            }
            (actual, expected) => panic!("{source}: actual={actual:?}, expected={expected:?}"),
        }
    }

    let deep = format!(
        "{}x{}",
        "(".repeat(MAX_EXPR_DEPTH + 1),
        ")".repeat(MAX_EXPR_DEPTH + 1)
    );
    for source in ["x+", deep.as_str(), "x+", "x+1"] {
        let node = graph.node_mut(id).unwrap();
        node.script = source.into();
        node.params.insert("x".into(), 3.);
        match parse(source) {
            Err(expected) => {
                assert_eq!(value(&mut evaluator, &graph, id).unwrap_err(), expected);
            }
            Ok(_) => assert_eq!(value(&mut evaluator, &graph, id).unwrap(), 4.),
        }
    }
}

#[test]
fn equal_formulas_on_different_nodes_share_no_variable_state() {
    let mut graph = Graph::default();
    let first = graph.add(NodeKind::Expression, [0.; 2]).unwrap();
    let second = graph.add(NodeKind::Expression, [100., 0.]).unwrap();
    for (id, x) in [(first, 2.), (second, 5.)] {
        let node = graph.node_mut(id).unwrap();
        node.script = "x*x".into();
        node.params.insert("x".into(), x);
    }

    let mut evaluator = Evaluator::default();
    let evaluation = evaluator.evaluate(&graph, &|| false);
    assert_eq!(
        evaluation.outputs[&first].as_ref().unwrap().branches[&vec![0]][0],
        Value::Number(4.)
    );
    assert_eq!(
        evaluation.outputs[&second].as_ref().unwrap().branches[&vec![0]][0],
        Value::Number(25.)
    );
    graph
        .node_mut(first)
        .unwrap()
        .params
        .insert("x".into(), 7.);
    let evaluation = evaluator.evaluate(&graph, &|| false);
    assert_eq!(
        evaluation.outputs[&first].as_ref().unwrap().branches[&vec![0]][0],
        Value::Number(49.)
    );
    assert_eq!(
        evaluation.outputs[&second].as_ref().unwrap().branches[&vec![0]][0],
        Value::Number(25.)
    );
}

#[test]
fn upstream_list_changes_recompute_every_item_with_the_same_formula() {
    let mut graph = Graph::default();
    let series = graph.add(NodeKind::Series, [0.; 2]).unwrap();
    let expression = graph.add(NodeKind::Expression, [200., 0.]).unwrap();
    graph.node_mut(series).unwrap().params.extend([
        ("start".into(), 1.),
        ("step".into(), 1.),
        ("count".into(), 3.),
    ]);
    graph.node_mut(expression).unwrap().script = "x*2+y".into();
    graph
        .node_mut(expression)
        .unwrap()
        .params
        .insert("y".into(), 1.);
    graph.connect(series, expression, "x").unwrap();
    let mut evaluator = Evaluator::default();
    for (start, expected) in [(1., [3., 5., 7.]), (4., [9., 11., 13.])] {
        graph
            .node_mut(series)
            .unwrap()
            .params
            .insert("start".into(), start);
        let evaluation = evaluator.evaluate(&graph, &|| false);
        assert!(!evaluation.cancelled);
        let tree = evaluation.outputs[&expression].as_ref().unwrap();
        assert_eq!(
            tree.branches[&vec![0]],
            expected.map(Value::Number).to_vec()
        );
    }
}
