use nodes::engine::Evaluator;
use nodes::model::Value;
use nodes::persistence;

#[test]
fn saved_reflect_only_array_does_not_require_a_second_mesh_budget() {
    let mut document =
        persistence::decode_project(include_bytes!("fixtures/mirror-array-budget.morph")).unwrap();
    let mut evaluator = Evaluator::default();
    let mut run = |p: &persistence::Project| {
        let reopened = persistence::decode_project(&serde_json::to_vec(p).unwrap()).unwrap();
        evaluator.evaluate(&reopened.graph, &|| false)
    };
    let output = run(&document);
    let original = output.outputs[&2].as_ref().unwrap();
    let reflected = output.outputs[&3].as_ref().unwrap();
    let [Value::Mesh(original)] = original.branches[&vec![0]].as_slice() else {
        panic!("expected one merged mesh");
    };
    let [Value::Mesh(reflected)] = reflected.branches[&vec![0]].as_slice() else {
        panic!("expected one reflected mesh");
    };
    assert_eq!(
        (original.vertices.len(), original.triangles.len()),
        (110600, 220800)
    );
    assert_eq!(reflected.vertices.len(), original.vertices.len());
    assert_eq!(reflected.triangles.len(), original.triangles.len());
    assert!(
        original
            .vertices
            .iter()
            .zip(&reflected.vertices)
            .all(|(a, b)| { [-a[0], a[1], a[2]] == *b })
    );
    assert!(
        original
            .triangles
            .iter()
            .zip(&reflected.triangles)
            .all(|(a, b)| { [a[0], a[2], a[1]] == *b })
    );

    document
        .graph
        .node_mut(3)
        .unwrap()
        .params
        .insert("keep".into(), 1.);
    let output = run(&document);
    assert!(
        output.outputs[&3]
            .as_ref()
            .unwrap_err()
            .contains("生成前に停止")
    );
}
