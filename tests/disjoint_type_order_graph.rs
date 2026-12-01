use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{NodeKind, Value};
use nodes::persistence;

fn check_error(output: &Evaluation) {
    let error = output.outputs[&4].as_ref().unwrap_err();
    assert!(error.contains("枝 {0;0}"), "{error}");
    assert!(error.contains("数値と点のみ"), "{error}");
}

fn check_value(output: &Evaluation, value: f64) {
    let tree = output.outputs[&4].as_ref().unwrap();
    let expected = vec![Value::Number(value)];
    assert_eq!(tree.branches.len(), 2);
    assert_eq!(tree.branches[&vec![0, 0]], expected);
    assert_eq!(tree.branches[&vec![0, 1]], expected);
}

#[test]
fn saved_disjoint_set_checks_both_branches_even_after_an_overlap() {
    let mut project =
        persistence::decode_project(include_bytes!("fixtures/disjoint-type-order.morph")).unwrap();
    let mut evaluator = Evaluator::default();
    let mut run = |p: &persistence::Project| {
        let reopened = persistence::decode_project(&serde_json::to_vec(p).unwrap()).unwrap();
        evaluator.evaluate(&reopened.graph, &|| false)
    };

    check_error(&run(&project));

    let set = project.graph.node_mut(4).unwrap();
    set.inputs.insert("a".into(), 3);
    set.inputs.insert("b".into(), 1);
    check_error(&run(&project));

    let concat = project.graph.node_mut(3).unwrap();
    concat.inputs.insert("a".into(), 2);
    concat.inputs.insert("b".into(), 1);
    check_error(&run(&project));

    let set = project.graph.node_mut(4).unwrap();
    set.inputs.insert("a".into(), 1);
    set.inputs.insert("b".into(), 1);
    check_value(&run(&project), 0.);

    let other = project.graph.node_mut(2).unwrap();
    other.kind = NodeKind::Number;
    other.params.clear();
    other.params.insert("value".into(), 10.);
    project
        .graph
        .node_mut(4)
        .unwrap()
        .inputs
        .insert("b".into(), 2);
    check_value(&run(&project), 1.);
}
