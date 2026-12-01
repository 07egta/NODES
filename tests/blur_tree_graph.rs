use nodes::engine::Evaluator;
use nodes::gh_maths::run_list;
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::persistence::{Project, decode_project};

fn nums(items: &[f64]) -> Vec<Value> {
    items.iter().copied().map(Value::Number).collect()
}

fn rows(center: [f64; 3]) -> Tree {
    let max = f64::MAX;
    Tree {
        branches: [
            (vec![2, 4], nums(&[max, center[0], max])),
            (vec![5], nums(&[-max, center[1], -max])),
            (vec![8], nums(&[2., center[2], 6.])),
            (vec![9, 3], vec![]),
        ]
        .into(),
    }
}

#[test]
fn blur_extreme_tree_keeps_finite_branches_after_native_reload() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let original = rows([0., 0., 100.]);
    graph.bake_node(source, &original).unwrap();
    let mut ids = Vec::new();
    for strength in [0., 0.5, 1.] {
        let node = graph.add(NodeKind::MathBlur, [0.; 2]).unwrap();
        graph
            .node_mut(node)
            .unwrap()
            .params
            .insert("strength".into(), strength);
        graph.connect(source, node, "values").unwrap();
        ids.push(node);
    }
    let bytes = serde_json::to_vec(&Project::new("finite blur", graph)).unwrap();
    let project = decode_project(&bytes).unwrap();
    let result = Evaluator::default().evaluate(&project.graph, &|| false);
    let max = f64::MAX;
    for (index, expected) in [
        original,
        rows([max * 0.5, -max * 0.5, 52.]),
        rows([max, -max, 4.]),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(result.outputs[&ids[index]], Ok(expected));
    }
}

#[test]
fn direct_blur_preserves_finite_endpoints_and_ordinary_mixing() {
    let max = f64::MAX;
    let values = nums(&[max, 0., max]);
    for (strength, mid) in [(0., 0.), (0.5, max * 0.5), (1., max)] {
        let s = nums(&[strength]);
        assert_eq!(
            run_list(
                NodeKind::MathBlur,
                &[&values, &s, &nums(&[1.]), &nums(&[1.])],
                &|| false
            ),
            Ok(nums(&[max, mid, max]))
        );
    }
    assert_eq!(
        run_list(
            NodeKind::MathBlur,
            &[
                &nums(&[10., 0., 20.]),
                &nums(&[0.5]),
                &nums(&[1.]),
                &nums(&[0.])
            ],
            &|| false
        ),
        Ok(nums(&[5., 7.5, 10.]))
    );
}
