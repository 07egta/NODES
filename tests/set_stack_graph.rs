use nodes::engine::Evaluator;
use nodes::gh_gaps2::run_list;
use nodes::model::{Graph, MAX_ITEMS, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{Project, decode_project};

fn nums(items: &[f64]) -> Vec<Value> {
    items.iter().copied().map(Value::Number).collect()
}

fn baked(graph: &mut Graph, values: &[f64]) -> NodeId {
    let id = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let tree = Tree {
        branches: [(vec![7, 1], nums(values))].into(),
    };
    graph.bake_node(id, &tree).unwrap();
    id
}

#[test]
fn saved_graph_rejects_fractional_or_negative_counts_without_rounding_them() {
    let mut graph = Graph::default();
    let values = baked(&mut graph, &[10., 20., 30.]);
    let mut targets = Vec::new();
    for counts in [&[2., 0.][..], &[1., 1.5][..], &[-0.25, 2.][..]] {
        let count_source = baked(&mut graph, counts);
        let id = graph.add(NodeKind::SetStack, [0.; 2]).unwrap();
        graph.connect(values, id, "list").unwrap();
        graph.connect(count_source, id, "counts").unwrap();
        targets.push(id);
    }
    let serialized = serde_json::to_vec(&Project::new("set stack counts", graph)).unwrap();
    let reopened = decode_project(&serialized).unwrap();
    let eval = Evaluator::default().evaluate(&reopened.graph, &|| false);
    assert_eq!(
        eval.outputs[&targets[0]].as_ref().unwrap().branches,
        [(vec![7, 1], nums(&[10., 10., 30., 30.]))].into(),
    );
    assert_eq!(
        [&eval.outputs[&targets[1]], &eval.outputs[&targets[2]]],
        [
            &Err("枝 {7;1}: 回数は 0 以上の整数にしてください。".into()),
            &Err("枝 {7;1}: 回数は 0 以上の整数にしてください。".into()),
        ],
    );
}

#[test]
fn direct_stack_keeps_integer_and_output_budget_contracts() {
    let data = nums(&[7.]);
    let stop = || false;
    for count in [1.5, -0.25, MAX_ITEMS as f64 + 0.25] {
        let values = nums(&[count]);
        assert_eq!(
            run_list(NodeKind::SetStack, &[&data, &values], &stop),
            Err("回数は 0 以上の整数にしてください。".into()),
        );
    }
    assert_eq!(
        run_list(NodeKind::SetStack, &[&data, &nums(&[-0.])], &stop),
        Ok(Vec::new()),
    );
    let largest = nums(&[MAX_ITEMS as f64]);
    assert_eq!(
        run_list(NodeKind::SetStack, &[&data, &largest], &stop)
            .unwrap()
            .len(),
        MAX_ITEMS
    );
    assert!(run_list(NodeKind::SetStack, &[&nums(&[1., 2.]), &largest], &stop).is_err());
}
