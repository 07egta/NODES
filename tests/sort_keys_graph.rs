use nodes::engine::Evaluator;
use nodes::gh_gaps2::run_list;
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{Project, decode_project};

fn numbers(n: &[f64]) -> Vec<Value> {
    n.iter().copied().map(Value::Number).collect()
}

fn bake(graph: &mut Graph, values: &[f64]) -> NodeId {
    let node = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let tree = Tree {
        branches: [(vec![2, 3], numbers(values)), (vec![8], vec![])].into(),
    };
    graph.bake_node(node, &tree).unwrap();
    node
}

#[test]
fn signed_zero_equal_keys_keep_their_input_order_after_native_reload() {
    let mut graph = Graph::default();
    let values = bake(&mut graph, &[11., 22., 33., 44., 55., 66.]);
    let keys = bake(&mut graph, &[1., 0., -1., -0., 0., 1.]);
    let sort = graph.add(NodeKind::SetSortByKeys, [0.; 2]).unwrap();
    graph.connect(values, sort, "values").unwrap();
    graph.connect(keys, sort, "keys").unwrap();
    let bytes = serde_json::to_vec(&Project::new("equal sort keys", graph)).unwrap();
    let loaded = decode_project(&bytes).unwrap();

    let result = Evaluator::default().evaluate(&loaded.graph, &|| false);
    let actual_keys = &result.outputs[&keys].as_ref().unwrap().branches[&vec![2, 3]];
    assert!(!actual_keys[1].number().unwrap().is_sign_negative());
    assert!(actual_keys[3].number().unwrap().is_sign_negative());
    assert_eq!(
        result.outputs[&sort].as_ref().unwrap().branches,
        [
            (vec![2, 3], numbers(&[33., 22., 44., 55., 11., 66.])),
            (vec![8], vec![])
        ]
        .into(),
    );
}

#[test]
fn direct_stable_sort_keeps_numeric_order_and_validates_keys() {
    let data = numbers(&[10., 20., 30., 40.]);
    let keys = numbers(&[0., -0., -2., 0.]);
    assert_eq!(
        run_list(NodeKind::SetSortByKeys, &[&data, &keys], &|| false),
        Ok(numbers(&[30., 10., 20., 40.]))
    );
    assert!(run_list(NodeKind::SetSortByKeys, &[&data, &keys[..2]], &|| false).is_err());
    let bad = numbers(&[0., f64::NAN, -2., 0.]);
    assert!(run_list(NodeKind::SetSortByKeys, &[&data, &bad], &|| false).is_err());
}
