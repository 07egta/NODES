use nodes::engine::Evaluator;
use nodes::model::Value;
use nodes::persistence;

#[test]
fn saved_sine_reciprocals_distinguish_nearby_valid_angles_from_the_origin() {
    let mut project =
        persistence::decode_project(include_bytes!("fixtures/trig-near-origin.morph")).unwrap();
    let mut evaluator = Evaluator::default();
    let mut run = |p: &persistence::Project| {
        let reopened = persistence::decode_project(&serde_json::to_vec(p).unwrap()).unwrap();
        evaluator.evaluate(&reopened.graph, &|| false)
    };
    let output = run(&project);
    for id in [2, 3] {
        let tree = output.outputs[&id].as_ref().unwrap();
        let reciprocal = 2_f64.powi(54);
        assert_eq!(tree.branches.len(), 2);
        assert_eq!(tree.branches[&vec![0, 0]], vec![Value::Number(-reciprocal)]);
        assert_eq!(tree.branches[&vec![0, 1]], vec![Value::Number(reciprocal)]);
    }

    for pole in [0., std::f64::consts::PI] {
        let series = project.graph.node_mut(0).unwrap();
        series.params.insert("start".into(), pole);
        series.params.insert("step".into(), 0.);
        let output = run(&project);
        for id in [2, 3] {
            let error = output.outputs[&id].as_ref().unwrap_err();
            assert!(error.contains("sin が 0"), "{error}");
        }
    }
}
