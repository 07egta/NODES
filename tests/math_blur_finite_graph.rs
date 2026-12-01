use nodes::engine::Evaluator;
use nodes::model::Value;
use nodes::persistence;

#[test]
fn saved_blur_handles_finite_neighbours_whose_sum_overflows() {
    let mut project =
        persistence::decode_project(include_bytes!("fixtures/math-blur-finite.morph")).unwrap();
    let high = 2_f64.powi(1023);
    let mut evaluator = Evaluator::default();
    for (strength, middle) in [(0., 1.), (0.5, 2_f64.powi(1022)), (1., high)] {
        project
            .graph
            .node_mut(6)
            .unwrap()
            .params
            .insert("strength".into(), strength);
        let reopened = persistence::decode_project(&serde_json::to_vec(&project).unwrap()).unwrap();
        let result = evaluator.evaluate(&reopened.graph, &|| false);
        let tree = result.outputs[&6].as_ref().unwrap();
        assert_eq!(tree.branches.len(), 2);
        let numbers = |xs: [f64; 3]| xs.map(Value::Number).to_vec();
        assert_eq!(tree.branches[&vec![0, 0]], numbers([high, middle, high]));
        assert_eq!(tree.branches[&vec![1, 0]], numbers([1., 2., 3.]));
    }
}
