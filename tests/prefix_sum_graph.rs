use nodes::{
    engine::Evaluator,
    gh_maths::run_list,
    model::{Graph, NodeKind, Tree, Value},
    persistence::{Project, decode_project},
};
fn vals(numbers: &[f64]) -> Vec<Value> {
    numbers.iter().copied().map(Value::Number).collect()
}

#[test]
fn cumulative_sum_last_item_matches_sum_after_save_reload() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let prefix = graph.add(NodeKind::MathMassAddition, [0.; 2]).unwrap();
    let total = graph.add(NodeKind::MassAddition, [0.; 2]).unwrap();
    graph
        .bake_node(
            source,
            &Tree {
                branches: [
                    (vec![2, 3], vals(&[1e16, 1., -1e16])),
                    (vec![4], vals(&[-1e16, 1., 1e16])),
                    (vec![7], vals(&[1., 3., -2.0])),
                    (vec![8, 1], vec![]),
                ]
                .into(),
            },
        )
        .unwrap();
    graph
        .connect(
            source,
            prefix,
            NodeKind::MathMassAddition.spec().inputs[0].key,
        )
        .unwrap();
    graph
        .connect(source, total, NodeKind::MassAddition.spec().inputs[0].key)
        .unwrap();
    let bytes = serde_json::to_vec(&Project::new("cumulative sum branch order", graph)).unwrap();
    let graph = decode_project(&bytes).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    let output = result.outputs[&prefix].as_ref().unwrap();
    assert_eq!(
        *output,
        Tree {
            branches: [
                (vec![2, 3], vals(&[1e16, 1e16, 1.])),
                (vec![4], vals(&[-1e16, -1e16, 1.])),
                (vec![7], vals(&[1., 4., 2.])),
                (vec![8, 1], vec![]),
            ]
            .into(),
        }
    );
    let sums = result.outputs[&total].as_ref().unwrap();
    for path in [&[2, 3][..], &[4], &[7]] {
        assert_eq!(output.branches[path].last(), sums.branches[path].first());
    }
}

#[test]
fn cumulative_sum_preserves_subnormals_and_rejects_an_unrepresentable_prefix() {
    let min = f64::from_bits(1);
    let input = vals(&[1., min, -1.]);
    let output = run_list(NodeKind::MathMassAddition, &[&input], &|| false).unwrap();
    assert_eq!(output[2].number().unwrap().to_bits(), 1);
    let max = f64::MAX;
    let overflow = vals(&[max, max, -max]);
    assert!(run_list(NodeKind::MathMassAddition, &[&overflow], &|| false).is_err());
    assert!(run_list(NodeKind::MathMassAddition, &[&vals(&[f64::NAN])], &|| false).is_err());
    assert_eq!(
        run_list(NodeKind::MathMassAddition, &[&[]], &|| false),
        Ok(vec![])
    );
}

#[test]
fn cumulative_sum_can_stop_midbranch() {
    use std::cell::Cell;
    let polls = Cell::new(0);
    let data = vec![Value::Number(1.); 128];
    let result = run_list(NodeKind::MathMassAddition, &[&data], &|| {
        polls.set(polls.get() + 1);
        polls.get() >= 12
    });
    assert!(result.is_err());
    assert!(polls.get() >= 12);
}
