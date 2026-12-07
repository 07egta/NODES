//! Structured scalar control-flow regressions through AST, IR and native graphs.
use nodes::cluster;
use nodes::engine::Evaluator;
use nodes::expr::{CompiledExpr, MAX_EXPR_NODES, parse};
use nodes::model::{Graph, NodeId, Tree, Value};
use nodes::persistence::{self, Project};

#[test]
fn conditional_evaluates_only_the_selected_arm() {
    let source = "if(eq(x,0),-0,1/x)";
    let ast = parse(source).unwrap();
    let ir = CompiledExpr::compile(source).unwrap();
    assert!(ir.instruction_count() <= MAX_EXPR_NODES);
    for (x, expected) in [(0., -0.0_f64), (-0., -0.), (2., 0.5), (-4., -0.25)] {
        assert_eq!(
            ast.eval([x, 0., 0., 0.]).unwrap().to_bits(),
            expected.to_bits()
        );
        assert_eq!(
            ir.eval([x, 0., 0., 0.]).unwrap().to_bits(),
            expected.to_bits()
        );
    }
    assert!(ir.eval([f64::NAN, 0., 0., 0.]).is_err());
}

#[test]
fn nested_branches_and_shared_registers_preserve_order_and_fresh_inputs() {
    let source = "if(x,if(y,x*x,sqrt(-1)),1/0)+x*x";
    let ast = parse(source).unwrap();
    let ir = CompiledExpr::compile(source).unwrap();
    for vars in [
        [2., 1., 0., 0.],
        [3., 1., 0., 0.],
        [2., 0., 0., 0.],
        [0., 1., 0., 0.],
        [2., 1., 0., 0.],
    ] {
        assert_eq!(ast.eval(vars), ir.eval(vars));
    }
    assert_eq!(ir.eval([2., 1., 0., 0.]), Ok(8.));
    assert_eq!(ir.eval([3., 1., 0., 0.]), Ok(18.));
    assert!(ir.eval([2., 0., 0., 0.]).unwrap_err().contains("平方根"));
    assert!(
        ir.eval([0., 1., 0., 0.])
            .unwrap_err()
            .contains("ゼロで割っています")
    );
    assert_eq!(ir.eval([2., 1., 0., 0.]), Ok(8.));
    // Errors in the condition win even if an arm would also fail.
    let invalid = "if(1/0,sqrt(-1),ln(0))";
    let error = parse(invalid).unwrap().eval([0.; 4]).unwrap_err();
    assert!(error.contains("ゼロで割っています"));
    assert_eq!(
        CompiledExpr::compile(invalid).unwrap().eval([0.; 4]),
        Err(error)
    );
}

#[test]
fn comparisons_and_nested_parser_limits_are_checked() {
    for (source, expected) in [
        ("lt(1,2)", 1.),
        ("le(2,2)", 1.),
        ("eq(-0,0)", 1.),
        ("ne(2,2)", 0.),
        ("gt(2,1)", 1.),
        ("ge(1,2)", 0.),
        ("if(-2,4,5)", 4.),
        ("if(0,1/0,6)", 6.),
    ] {
        assert_eq!(parse(source).unwrap().eval([0.; 4]), Ok(expected));
        assert_eq!(
            CompiledExpr::compile(source).unwrap().eval([0.; 4]),
            Ok(expected)
        );
    }
    for invalid in ["if(1,2)", "if(1,2,3,4)", "lt(1)", "if(0,unknown,1)"] {
        assert!(parse(invalid).is_err());
        assert!(CompiledExpr::compile(invalid).is_err());
    }
    let deep = format!("{}1{}", "if(1,".repeat(30), ",0)".repeat(30));
    assert!(parse(&deep).is_err());
    assert!(CompiledExpr::compile(&deep).is_err());
}

fn sample() -> Graph {
    persistence::decode_project(include_bytes!(
        "../examples/optimization/02-conditional-iteration.morph"
    ))
    .unwrap()
    .graph
}

fn output(evaluator: &mut Evaluator, graph: &Graph, id: NodeId) -> Tree {
    evaluator
        .evaluate(graph, &|| false)
        .outputs
        .remove(&id)
        .unwrap()
        .unwrap()
}

fn x_coordinates(tree: &Tree) -> Vec<f64> {
    tree.branches
        .values()
        .flatten()
        .map(|value| match value {
            Value::Point([x, y, z]) => {
                assert_eq!((*y, *z), (0., 0.));
                *x
            }
            other => panic!("expected a point, got {other:?}"),
        })
        .collect()
}

#[test]
fn native_example_generates_expected_sequence_points_and_convergence() {
    let graph = sample();
    graph.validate().unwrap();
    let mut evaluator = Evaluator::default();
    let expected = vec![0., 10., 20., 30., 35., 40., 45.];
    let history = output(&mut evaluator, &graph, 0);
    assert_eq!(history.branches.len(), 1);
    assert_eq!(
        history.branches.get(&vec![0]).unwrap(),
        &expected
            .iter()
            .copied()
            .map(Value::Number)
            .collect::<Vec<_>>()
    );
    assert_eq!(x_coordinates(&output(&mut evaluator, &graph, 1)), expected);
    assert_eq!(
        output(&mut evaluator, &graph, 2),
        Tree::single(Value::Number(3.))
    );
    assert_eq!(
        output(&mut evaluator, &graph, 3),
        Tree::single(Value::Number(0.))
    );
}

#[test]
fn nested_reusable_clusters_recompute_after_conditional_edit_and_reload() {
    let mut graph = sample();
    let inner = cluster::group_nodes(&mut graph, &[0, 1], "Conditional points").unwrap();
    let outer = cluster::group_nodes(&mut graph, &[inner], "Nested conditional points").unwrap();
    graph.validate().unwrap();
    let mut evaluator = Evaluator::default();
    let expected = vec![0., 10., 20., 30., 35., 40., 45.];
    assert_eq!(
        x_coordinates(&output(&mut evaluator, &graph, outer)),
        expected
    );
    assert_eq!(
        x_coordinates(&output(&mut evaluator, &graph, outer)),
        expected
    );
    graph.clusters[0].graph.node_mut(0).unwrap().script = "if(lt(y,3),x+2,x+1)".into();
    let changed = vec![0., 2., 4., 6., 7., 8., 9.];
    assert_eq!(
        x_coordinates(&output(&mut evaluator, &graph, outer)),
        changed
    );

    let bytes = serde_json::to_vec(&Project::new("Conditional points", graph)).unwrap();
    let loaded = persistence::decode_project(&bytes).unwrap();
    assert_eq!(
        x_coordinates(&output(&mut Evaluator::default(), &loaded.graph, outer)),
        changed
    );
}
