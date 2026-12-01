use nodes::engine::Evaluator;
use nodes::model::Value;
use nodes::persistence;

#[test]
fn saved_identically_weighted_branch_returns_the_arithmetic_mean() {
    let mut project =
        persistence::decode_project(include_bytes!("fixtures/weighted-uniform-tiny.morph"))
            .unwrap();
    let expected = vec![Value::Number(3. * 2_f64.powi(-801))];
    let mut evaluator = Evaluator::default();
    for (step, control) in [(0., 4.), (2., 5.)] {
        project
            .graph
            .node_mut(5)
            .unwrap()
            .params
            .insert("step".into(), step);
        let reopened = persistence::decode_project(&serde_json::to_vec(&project).unwrap()).unwrap();
        let evaluation = evaluator.evaluate(&reopened.graph, &|| false);
        let result = evaluation.outputs[&8].as_ref().unwrap();
        assert_eq!(result.branches.len(), 2);
        assert_eq!(result.branches[&vec![0, 0]], expected);
        assert_eq!(result.branches[&vec![1, 0]], vec![Value::Number(control)]);
    }
}
