use nodes::engine::Evaluator;
use nodes::gh_sets::run_list;
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{Project, decode_project};

fn bake(graph: &mut Graph, tree: Tree) -> NodeId {
    let id = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    graph.bake_node(id, &tree).unwrap();
    id
}

#[test]
fn nearest_nodes_preserve_type_paths_and_stable_ties_after_native_reload() {
    let far_tiny = Value::Point([4e-200, 0., 0.]);
    let near_tiny = Value::Point([1e-200, 2e-200, 0.]);
    let far_number = Value::Number(1.6e308);
    let near_number = Value::Number(9e307);
    let first_tie = Value::Point([-2., 0., 0.]);
    let targets = Tree {
        branches: [
            (vec![2, 0], vec![Value::Point([0.; 3])]),
            (vec![4], vec![Value::Number(-1e308)]),
            (vec![8, 9], vec![Value::Point([0.; 3])]),
            (vec![11, 1, 1], vec![]),
        ]
        .into(),
    };
    let inputs = Tree {
        branches: [
            (vec![2, 0], vec![far_tiny, near_tiny.clone()]),
            (vec![4], vec![far_number, near_number.clone()]),
            (
                vec![8, 9],
                vec![first_tie.clone(), Value::Point([2., 0., 0.])],
            ),
            (vec![11, 1, 1], vec![Value::Number(0.)]),
        ]
        .into(),
    };
    let mut graph = Graph::default();
    let list = bake(&mut graph, inputs);
    let target = bake(&mut graph, targets);
    let mut make = |kind| {
        let id = graph.add(kind, [0.; 2]).unwrap();
        graph.connect(list, id, "list").unwrap();
        graph.connect(target, id, "targets").unwrap();
        id
    };
    let nearest = make(NodeKind::SetClosestMember);
    let index = make(NodeKind::SetClosestIndex);

    let persisted = serde_json::to_vec(&Project::new("nearest tree branches", graph)).unwrap();
    let graph = decode_project(&persisted).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        result.outputs[&index].as_ref().unwrap().branches,
        [
            (vec![2, 0], vec![Value::Number(1.)]),
            (vec![4], vec![Value::Number(1.)]),
            (vec![8, 9], vec![Value::Number(0.)]),
            (vec![11, 1, 1], vec![]),
        ]
        .into()
    );
    assert_eq!(
        result.outputs[&nearest].as_ref().unwrap().branches,
        [
            (vec![2, 0], vec![near_tiny]),
            (vec![4], vec![near_number]),
            (vec![8, 9], vec![first_tie]),
            (vec![11, 1, 1], vec![]),
        ]
        .into()
    );
}

#[test]
fn direct_nearest_computes_order_when_all_3d_distances_exceed_f64_max() {
    // The public branch adapter accepts all finite points; the actual graph's
    // checked payloads have a smaller coordinate limit.
    let max = f64::MAX;
    let target = vec![Value::Point([-max; 3])];
    let far = Value::Point([max; 3]);
    let nearer = Value::Point([0.; 3]);
    let set = vec![far, nearer.clone()];
    assert_eq!(
        run_list(NodeKind::SetClosestIndex, &[&set, &target], &|| false),
        Ok(vec![Value::Number(1.)])
    );
    assert_eq!(
        run_list(NodeKind::SetClosestMember, &[&set, &target], &|| false),
        Ok(vec![nearer])
    );
}
