use nodes::engine::Evaluator;
use nodes::persistence;

#[test]
fn saved_golden_ratio_rounds_subnormal_factors_only_once() {
    let mut project =
        persistence::decode_project(include_bytes!("fixtures/golden-ratio-subnormal.morph"))
            .unwrap();
    let mut evaluator = Evaluator::default();
    let mut run = |p: &persistence::Project| {
        let reopened = persistence::decode_project(&serde_json::to_vec(p).unwrap()).unwrap();
        evaluator.evaluate(&reopened.graph, &|| false)
    };
    let output = run(&project);
    let input = output.outputs[&3].as_ref().unwrap();
    let result = output.outputs[&4].as_ref().unwrap();
    assert_eq!(result.branches.len(), 2);
    for (index, sign) in [(0, 1 << 63), (1, 0)] {
        let path = vec![0, index];
        assert_eq!(
            input.branches[&path][0].number().unwrap().to_bits(),
            sign | 7
        );
        assert_eq!(
            result.branches[&path][0].number().unwrap().to_bits(),
            sign | 11
        );
    }

    project
        .graph
        .node_mut(1)
        .unwrap()
        .params
        .insert("x".into(), 0.);
    let normal = run(&project);
    let result = normal.outputs[&4].as_ref().unwrap();
    assert_eq!(
        result.branches[&vec![0, 0]][0].number().unwrap(),
        -11.326_237_921_249_264
    );
    assert_eq!(
        result.branches[&vec![0, 1]][0].number().unwrap(),
        11.326_237_921_249_264
    );
}
