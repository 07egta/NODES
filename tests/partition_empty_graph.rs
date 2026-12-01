use nodes::{
    data_tree::partition,
    engine::Evaluator,
    model::{Graph, NodeKind, Tree, Value},
    persistence::{Project, decode_project},
};
fn vals(numbers: &[f64]) -> Vec<Value> {
    numbers.iter().copied().map(Value::Number).collect()
}
fn fixture() -> Tree {
    Tree {
        branches: [
            (vec![2], vals(&[1., 2., 3., 4., 5.])),
            (vec![2, 0], vec![]),
            (vec![2, 2], vec![]),
            (vec![2, 3], vals(&[10., 11.])),
            (vec![4, 9], vals(&[20., 21., 22.])),
            (vec![8], vec![]),
        ]
        .into(),
    }
}
fn expected() -> Tree {
    Tree {
        branches: [
            (vec![2, 0], vec![]),
            (vec![2, 1], vals(&[1., 2.])),
            (vec![2, 2], vec![]),
            (vec![2, 3], vals(&[3., 4.])),
            (vec![2, 3, 0], vals(&[10., 11.])),
            (vec![2, 4], vals(&[5.])),
            (vec![4, 9, 0], vals(&[20., 21.])),
            (vec![4, 9, 1], vals(&[22.])),
            (vec![8], vec![]),
        ]
        .into(),
    }
}

#[test]
fn partition_preserves_reserved_empty_paths_and_all_chunk_order() {
    assert_eq!(partition(&fixture(), 2), Ok(expected()));
}

#[test]
fn partition_preserves_empty_paths_in_a_reloaded_project() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let chunks = graph.add(NodeKind::PartitionList, [0.; 2]).unwrap();
    graph.bake_node(source, &fixture()).unwrap();
    graph.connect(source, chunks, "tree").unwrap();
    let bytes = serde_json::to_vec(&Project::new("partition empty child", graph)).unwrap();
    let graph = decode_project(&bytes).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(result.outputs[&chunks], Ok(expected()));
}
