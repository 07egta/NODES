use nodes::engine::Evaluator;
use nodes::model::Value;
use nodes::persistence::decode_project;

#[test]
fn field_example_decodes_evaluates_and_roundtrips() {
    let bytes = include_bytes!("../examples/omega08_curl_field.morph");
    let project = decode_project(bytes).unwrap();
    let restored = decode_project(&serde_json::to_vec(&project).unwrap()).unwrap();
    assert_eq!(project, restored);
    let mut evaluator = Evaluator::default();
    let result = evaluator.evaluate(&restored.graph, &|| false);
    assert!(!result.cancelled);
    assert_eq!(result.outputs.len(), 6);
    for (id, output) in &result.outputs {
        assert!(output.is_ok(), "node {id}: {output:?}");
    }
    for id in [4, 5] {
        let tree = result.outputs[&id].as_ref().unwrap();
        let mut values = tree.branches.values().flatten().peekable();
        assert!(values.peek().is_some());
        for value in values {
            let Value::Curve(c) = value else {
                panic!("expected a sampled curve");
            };
            assert!(c.points.len() >= 2);
            assert!(c.points.iter().flatten().all(|x| x.is_finite()));
        }
    }
}
