use nodes::{
    engine::Evaluator,
    model::{Graph, NodeKind, Tree, Value},
    multi_port::{PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT, Z_PORT},
    persistence::{Project, decode_project},
};

fn point_input() -> Tree {
    Tree {
        branches: [
            (
                vec![2, 3],
                vec![Value::Point([7., 8., 9.]), Value::Point([1., 2., 3.])],
            ),
            (vec![5], vec![]),
        ]
        .into(),
    }
}

fn projection(axis: usize) -> Tree {
    Tree {
        branches: [
            (
                vec![2, 3],
                vec![
                    Value::Number([7., 8., 9.][axis]),
                    Value::Number([1., 2., 3.][axis]),
                ],
            ),
            (vec![5], vec![]),
        ]
        .into(),
    }
}

#[test]
fn v2_coordinates_preserve_no_branches_and_distinguish_explicit_empties() {
    let mut graph = Graph::default();
    let empty = graph.add(NodeKind::Point, [0.; 2]).unwrap();
    let mixed = graph.add(NodeKind::Point, [0.; 2]).unwrap();
    let stats = graph.add(NodeKind::TreeStatistics, [0.; 2]).unwrap();
    graph.bake_node(empty, &Tree::default()).unwrap();
    graph.bake_node(mixed, &point_input()).unwrap();
    let mut doc = PortProject::from_legacy(Project::new("XYZ tree topology", graph)).unwrap();
    let x = PortRef {
        node: empty,
        port: X_PORT,
    };
    doc.connect(x, stats, NodeKind::TreeStatistics.spec().inputs[0].key)
        .unwrap();
    let doc = PortProject::decode(&doc.encode().unwrap()).unwrap();

    let mut evaluator = PortEvaluator::default();
    let requested: Vec<_> = [empty, mixed]
        .into_iter()
        .flat_map(|node| [X_PORT, Y_PORT, Z_PORT].map(move |port| PortRef { node, port }))
        .collect();
    for _ in 0..2 {
        let result = evaluator.evaluate(&doc, &requested, &|| false).unwrap();
        assert_eq!(
            result.outputs[&PortRef::primary(empty)],
            Ok(Tree::default())
        );
        assert_eq!(result.outputs[&PortRef::primary(mixed)], Ok(point_input()));
        for (axis, port) in [X_PORT, Y_PORT, Z_PORT].into_iter().enumerate() {
            assert_eq!(
                result.outputs[&PortRef { node: empty, port }],
                Ok(Tree::default())
            );
            assert_eq!(
                result.outputs[&PortRef { node: mixed, port }],
                Ok(projection(axis))
            );
        }
        assert_eq!(
            result.outputs[&PortRef::primary(stats)],
            Ok(Tree::default())
        );
    }
}

#[test]
fn legacy_point_component_preserves_zero_branch_source_when_axis_is_given() {
    let mut graph = Graph::default();
    let points = graph.add(NodeKind::Point, [0.; 2]).unwrap();
    let axes = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let xyz = graph.add(NodeKind::PointComponent, [0.; 2]).unwrap();
    graph.bake_node(points, &Tree::default()).unwrap();
    graph
        .bake_node(
            axes,
            &Tree {
                branches: [
                    (vec![4], vec![Value::Number(0.)]),
                    (vec![6, 1], vec![Value::Number(2.)]),
                ]
                .into(),
            },
        )
        .unwrap();
    graph.connect(points, xyz, "point").unwrap();
    graph.connect(axes, xyz, "axis").unwrap();
    let bytes = serde_json::to_vec(&Project::new("zero branches versus axes", graph)).unwrap();
    let graph = decode_project(&bytes).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(result.outputs[&xyz], Ok(Tree::default()));
}
