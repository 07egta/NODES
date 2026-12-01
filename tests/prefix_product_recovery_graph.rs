use nodes::engine::Evaluator;
use nodes::model::Value;
use nodes::persistence;

#[test]
fn saved_cumulative_products_recover_after_a_zero_rounded_prefix() {
    let project =
        persistence::decode_project(include_bytes!("fixtures/prefix-product-recovery.morph"))
            .unwrap();
    let reopened = persistence::decode_project(&serde_json::to_vec(&project).unwrap()).unwrap();
    let evaluation = Evaluator::default().evaluate(&reopened.graph, &|| false);
    let result = evaluation.outputs[&7].as_ref().unwrap();
    let small = 2_f64.powi(-700);
    let values = |numbers: [f64; 3]| numbers.map(Value::Number).to_vec();
    assert_eq!(result.branches.len(), 2);
    assert_eq!(result.branches[&vec![0, 0]], values([small, 0., small]));
    assert_eq!(result.branches[&vec![1, 0]], values([small, 1., small]));
}
