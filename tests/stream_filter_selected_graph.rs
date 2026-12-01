use nodes::engine::Evaluator;
use nodes::model::Value;
use nodes::persistence;

#[test]
fn saved_stream_filter_only_requires_the_selected_arm() {
    let mut project =
        persistence::decode_project(include_bytes!("fixtures/stream-filter-selected.morph"))
            .unwrap();
    let mut evaluator = Evaluator::default();
    let output = evaluator.evaluate(&project.graph, &|| false);
    let tree = output.outputs[&5].as_ref().unwrap();
    assert_eq!(tree, output.outputs[&4].as_ref().unwrap());
    assert!(tree.branches[&vec![0, 0]].is_empty());
    assert_eq!(tree.branches[&vec![0, 1]], vec![Value::Number(20.)]);

    let node = project.graph.node_mut(5).unwrap();
    node.params.insert("gate".into(), 1.);
    let output = evaluator.evaluate(&project.graph, &|| false);
    assert!(
        output.outputs[&5]
            .as_ref()
            .unwrap_err()
            .contains("データ B")
    );

    let node = project.graph.node_mut(5).unwrap();
    node.inputs.remove("a");
    node.inputs.insert("b".into(), 4);
    let output = evaluator.evaluate(&project.graph, &|| false);
    assert_eq!(output.outputs[&5].as_ref().unwrap(), tree);

    // When both arms are connected, ordinary gate switching still selects just
    // one complete topology (the flat control is distinct from the graft).
    let node = project.graph.node_mut(5).unwrap();
    node.inputs.insert("a".into(), 0);
    node.params.insert("gate".into(), 0.);
    let output = evaluator.evaluate(&project.graph, &|| false);
    assert_eq!(
        output.outputs[&5].as_ref().unwrap(),
        output.outputs[&0].as_ref().unwrap()
    );
}
