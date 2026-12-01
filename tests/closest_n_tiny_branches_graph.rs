use nodes::engine::Evaluator;
use nodes::model::{Graph, Tree, Value};
use nodes::persistence;

fn nearest(graph: &Graph) -> Tree {
    Evaluator::default()
        .evaluate(graph, &|| false)
        .outputs
        .remove(&6)
        .unwrap()
        .unwrap()
}

#[test]
fn saved_closest_n_keeps_paths_and_ranks_tiny_distinct_distances() {
    let mut project =
        persistence::decode_project(include_bytes!("fixtures/closest-n-tiny-branches.morph"))
            .unwrap();
    let result = nearest(&project.graph);
    for (path, expected) in [
        (vec![0, 0], [1e-200, 0., 0.]),
        (vec![1, 0], [0., -3e-200, 0.]),
    ] {
        let [Value::Point(actual)] = result.branches[&path].as_slice() else {
            panic!("expected exactly one point at {path:?}");
        };
        for (a, b) in actual.iter().zip(expected) {
            assert!((a - b).abs() < 1e-215, "{actual:?} != {expected:?}");
        }
    }
    assert_eq!(result.branches.len(), 2);

    // Ordinary equal-distance points are returned in their input order.
    for (id, start, step) in [(0, 1., -2.), (2, -1., 2.)] {
        let series = project.graph.node_mut(id).unwrap();
        series.params.insert("start".into(), start);
        series.params.insert("step".into(), step);
    }
    project
        .graph
        .node_mut(6)
        .unwrap()
        .params
        .insert("count".into(), 2.);
    let result = nearest(&project.graph);
    assert_eq!(
        result.branches[&vec![0, 0]],
        vec![Value::Point([1., 0., 0.]), Value::Point([-1., 0., 0.])]
    );
    assert_eq!(
        result.branches[&vec![1, 0]],
        vec![Value::Point([0., -1., 0.]), Value::Point([0., 1., 0.])]
    );
}
