use nodes::{
    engine::Evaluator,
    model::{Graph, NodeId, NodeKind, Value},
    persistence::Project,
};

fn add(g: &mut Graph, kind: NodeKind, settings: &[(&str, f64)], formula: &str) -> NodeId {
    let id = g.add(kind, [0., 0.]).unwrap();
    let n = g.node_mut(id).unwrap();
    n.params
        .extend(settings.iter().map(|(k, v)| (k.to_string(), *v)));
    if !formula.is_empty() {
        n.script = formula.into();
    }
    id
}

#[test]
fn quadratic_search_and_projected_gradient() {
    let mut g = Graph::default();
    let grid = add(
        &mut g,
        NodeKind::OptGridSearch,
        &[("steps", 21.)],
        "(x - 3)^2",
    );
    let grad = add(&mut g, NodeKind::OptGradientDescent, &[], "(x - 3)^2");
    let edge = add(&mut g, NodeKind::OptGradientDescent, &[], "(x - 20)^2");
    let anneal = add(
        &mut g,
        NodeKind::OptAnnealing,
        &[("steps", 1024.), ("time_ms", 2000.)],
        "(x - 3)^2",
    );
    let a = Evaluator::default().evaluate(&g, &|| false);
    let b = Evaluator::default().evaluate(&g, &|| false);
    let value = |id| {
        a.outputs[&id].as_ref().unwrap().branches[&vec![0]][0]
            .number()
            .unwrap()
    };
    assert_eq!(value(grid), 3.);
    assert!((value(grad) - 3.).abs() < 1e-5);
    assert_eq!(value(edge), 10.);
    assert!((value(anneal) - 3.).abs() < 0.1);
    assert_eq!(a.outputs[&anneal], b.outputs[&anneal]);
}

#[test]
fn loop_convergence_error_and_expression_cache_invalidation() {
    let mut g = Graph::default();
    let repeat = add(&mut g, NodeKind::IterationRepeat, &[("steps", 4.)], "x + y");
    let until = add(&mut g, NodeKind::IterationUntil, &[], "(x + 2) / 2");
    let fail = add(&mut g, NodeKind::IterationUntil, &[("steps", 4.)], "x + 1");
    let mut engine = Evaluator::default();
    let first = engine.evaluate(&g, &|| false);
    let value = |id| {
        first.outputs[&id].as_ref().unwrap().branches[&vec![0]][0]
            .number()
            .unwrap()
    };
    assert_eq!(value(repeat), 6.);
    assert!((value(until) - 2.).abs() < 1e-6);
    assert!(first.outputs[&fail].is_err());
    g.node_mut(repeat).unwrap().script = "x + 2".into();
    let second = engine.evaluate(&g, &|| false);
    assert_eq!(
        second.outputs[&repeat].as_ref().unwrap().branches[&vec![0]],
        vec![Value::Number(8.)]
    );
}

#[test]
fn pareto_retains_tradeoffs_and_rejects_mismatched_lengths() {
    let mut g = Graph::default();
    let a = add(
        &mut g,
        NodeKind::Range,
        &[("start", 0.), ("end", 3.), ("count", 4.)],
        "",
    );
    let b = add(
        &mut g,
        NodeKind::Range,
        &[("start", 0.), ("end", 3.), ("count", 4.)],
        "",
    );
    let p = add(&mut g, NodeKind::OptParetoIndices, &[], "");
    g.connect(a, p, "a").unwrap();
    g.connect(b, p, "b").unwrap();
    let result = Evaluator::default().evaluate(&g, &|| false);
    assert_eq!(
        result.outputs[&p].as_ref().unwrap().branches[&vec![0]],
        vec![Value::Number(0.)]
    );
    g.node_mut(b).unwrap().params.insert("count".into(), 3.);
    assert!(Evaluator::default().evaluate(&g, &|| false).outputs[&p].is_err());
}

#[test]
fn editable_example_evaluates() {
    let project: Project = serde_json::from_str(include_str!(
        "../examples/optimization/01-bounded-search.morph"
    ))
    .unwrap();
    project.validate().unwrap();
    let result = Evaluator::default().evaluate(&project.graph, &|| false);
    assert!(result.outputs.values().all(Result::is_ok));
    let value = result.outputs[&0].as_ref().unwrap().branches[&vec![0]][0]
        .number()
        .unwrap();
    assert!((value - 3.).abs() < 1e-5);
}
