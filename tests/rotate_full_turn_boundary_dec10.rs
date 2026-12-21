//! Analytic graph contracts for the existing degree-based world-axis Rotate.
use nodes::engine::Evaluator;
use nodes::model::{Curve, Graph, NodeKind, Tree, Value};
use std::sync::Arc;

fn rotate(source: Value, angle: f64, axis: u8) -> Value {
    let mut graph = Graph::default();
    // Fixed input lets us exercise valid model coordinates beyond the Point
    // node's narrower numeric editor range, without bypassing the evaluator.
    let input = graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    graph.bake_node(input, &Tree::single(source)).unwrap();
    let node = graph.add(NodeKind::Rotate, [100., 0.]).unwrap();
    let params = &mut graph.node_mut(node).unwrap().params;
    params.insert("angle".into(), angle);
    params.insert("axis".into(), f64::from(axis));
    graph.connect(input, node, "geometry").unwrap();
    graph.validate().unwrap();
    let evaluation = Evaluator::default().evaluate(&graph, &|| false);
    let tree = evaluation.outputs[&node].as_ref().unwrap();
    assert_eq!(tree.item_count(), 1);
    tree.branches.values().flatten().next().unwrap().clone()
}

fn near(actual: [f64; 3], expected: [f64; 3]) {
    for (a, e) in actual.into_iter().zip(expected) {
        assert!((a - e).abs() <= 1e-12, "{a} != {e}");
    }
}

#[test]
fn whole_turns_keep_boundary_points_on_all_world_axes() {
    for point in [[1e9, 1e9, 1e9], [-1e9, -1e9, -1e9]] {
        for axis in 0..3 {
            for angle in [-720., -360., 0., 360., 720.] {
                assert_eq!(
                    rotate(Value::Point(point), angle, axis),
                    Value::Point(point),
                    "axis={axis}, angle={angle}"
                );
            }
        }
    }
}

#[test]
fn whole_turn_keeps_line_endpoints_and_open_flag() {
    let points = vec![[1e9, 1e9, 0.], [1e9 - 16., 1e9, 0.]];
    let source = Value::Curve(Arc::new(Curve {
        points: points.clone(),
        closed: false,
        geometry: None,
    }));
    for angle in [-360., 360.] {
        let Value::Curve(curve) = rotate(source.clone(), angle, 2) else {
            panic!("expected curve");
        };
        assert_eq!(curve.points, points);
        assert!(!curve.closed);
    }
}

#[test]
fn signed_non_whole_turns_remain_right_handed() {
    for (axis, angle, expected) in [
        (0, 90., [2., -4., 3.]),
        (1, -90., [-4., 3., 2.]),
        (2, -90., [3., -2., 4.]),
        (2, 450., [-3., 2., 4.]),
    ] {
        let Value::Point(point) = rotate(Value::Point([2., 3., 4.]), angle, axis) else {
            panic!("expected point");
        };
        near(point, expected);
    }
}
