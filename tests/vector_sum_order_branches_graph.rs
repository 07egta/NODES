use nodes::engine::Evaluator;
use nodes::model::Value;
use nodes::persistence;

#[test]
fn saved_vector_sum_preserves_small_residuals_independent_of_branch_item_order() {
    let document =
        persistence::decode_project(include_bytes!("fixtures/vector-sum-order-branches.morph"))
            .unwrap();
    let reopened = persistence::decode_project(&serde_json::to_vec(&document).unwrap()).unwrap();
    let output = Evaluator::default().evaluate(&reopened.graph, &|| false);
    let tree = output.outputs[&8].as_ref().unwrap();
    assert_eq!(tree.branches.len(), 2);
    let expected = vec![Value::Point([1e-18, -2e-18, 3e-18])];
    assert_eq!(tree.branches[&vec![0, 0]], expected);
    assert_eq!(tree.branches[&vec![1, 0]], expected);
}
