use nodes::engine::Evaluator;
use nodes::model::Value;
use nodes::persistence;

#[test]
fn saved_polyline_keeps_an_empty_branch_without_dropping_its_valid_sibling() {
    let mut document =
        persistence::decode_project(include_bytes!("fixtures/polyline-empty-sibling.morph"))
            .unwrap();
    let mut evaluator = Evaluator::default();
    let mut run = |p: &persistence::Project| {
        let reopened = persistence::decode_project(&serde_json::to_vec(p).unwrap()).unwrap();
        evaluator.evaluate(&reopened.graph, &|| false)
    };
    let output = run(&document);
    let tree = output.outputs[&5].as_ref().unwrap();
    assert_eq!(tree.branches.len(), 2);
    assert!(tree.branches[&vec![0, 0]].is_empty());
    let [Value::Curve(curve)] = tree.branches[&vec![1, 0]].as_slice() else {
        panic!("expected one exact polyline in the valid branch");
    };
    assert!(curve.geometry.is_some());
    assert!(!curve.closed);
    assert_eq!(curve.points, [[10., 0., 0.], [20., 0., 0.]]);

    document
        .graph
        .node_mut(0)
        .unwrap()
        .params
        .insert("count".into(), 1.);
    let singleton = run(&document);
    let error = singleton.outputs[&5].as_ref().unwrap_err();
    assert!(
        error.contains("枝 {0;0}") && error.contains("曲線には"),
        "{error}"
    );
}
