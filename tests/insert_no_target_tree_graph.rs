use nodes::engine::Evaluator;
use nodes::model::Value;
use nodes::persistence;

#[test]
fn saved_insert_items_distinguishes_missing_targets_from_empty_lists() {
    let mut project =
        persistence::decode_project(include_bytes!("fixtures/insert-no-target-tree.morph"))
            .unwrap();
    let mut evaluator = Evaluator::default();
    let mut run = |p: &persistence::Project| {
        let reopened = persistence::decode_project(&serde_json::to_vec(p).unwrap()).unwrap();
        evaluator.evaluate(&reopened.graph, &|| false)
    };
    let evaluation = run(&project);
    let input = evaluation.outputs[&1].as_ref().unwrap();
    assert!(input.branches.is_empty());
    assert!(evaluation.outputs[&3].as_ref().unwrap().branches.is_empty());

    let insert = project.graph.node_mut(3).unwrap();
    insert.inputs.insert("list".into(), 0);
    let evaluation = run(&project);
    let input = evaluation.outputs[&0].as_ref().unwrap();
    assert!(input.branches[&vec![0]].is_empty());
    let result = evaluation.outputs[&3].as_ref().unwrap();
    assert_eq!(result.branches.len(), 1);
    assert_eq!(result.branches[&vec![0]], vec![Value::Number(42.)]);

    // Flatten is an explicit conversion to one branch and runs before the
    // target check. Users can deliberately insert into that empty list.
    let insert = project.graph.node_mut(3).unwrap();
    insert.inputs.insert("list".into(), 1);
    insert.params.insert("__tree_port:list".into(), 1.);
    let evaluation = run(&project);
    let result = evaluation.outputs[&3].as_ref().unwrap();
    assert_eq!(result.branches.len(), 1);
    assert_eq!(result.branches[&vec![0]], vec![Value::Number(42.)]);

    project
        .graph
        .node_mut(0)
        .unwrap()
        .params
        .insert("count".into(), 2.);
    let evaluation = run(&project);
    let result = evaluation.outputs[&3].as_ref().unwrap();
    assert_eq!(
        result.branches[&vec![0]],
        [42., 10., 20.].map(Value::Number)
    );
}
