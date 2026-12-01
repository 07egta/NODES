use nodes::engine::Evaluator;
use nodes::gh_curve_surface::run_item;
use nodes::model::{Curve, Graph, NodeId, NodeKind as K, Value};
use nodes::persistence::{Project, decode_project};
use std::sync::Arc;

fn node(graph: &mut Graph, kind: K) -> NodeId {
    graph.add(kind, [0.; 2]).unwrap()
}

fn assert_path(result: &[Value], expected_x: &[f64]) {
    assert_eq!(result.len(), expected_x.len());
    for (actual, x) in result.iter().zip(expected_x) {
        let Value::Point(p) = actual else {
            panic!("expected point")
        };
        assert!((p[0] - x).abs() < 1e-9, "{p:?} vs {x}");
        assert_eq!([p[1], p[2]], [4., -3.]);
    }
}

#[test]
fn saved_chord_division_finds_crossings_on_short_edges_in_both_directions() {
    let mut graph = Graph::default();
    let mut check = Vec::new();
    for (path, expected_x) in [
        ([0., 0.9999998, 1.0000002, 2.5], [0., 1., 2.]),
        ([2., 1.0000002, 0.9999998, -0.5], [2., 1., 0.]),
    ] {
        let mut joined = None;
        for x in path {
            let point = node(&mut graph, K::Point);
            let p = &mut graph.node_mut(point).unwrap().params;
            for (key, value) in [("x", x), ("y", 4.), ("z", -3.)] {
                p.insert(key.into(), value);
            }
            joined = Some(if let Some(old) = joined {
                let join = node(&mut graph, K::MergeTree);
                graph.connect(old, join, "a").unwrap();
                graph.connect(point, join, "b").unwrap();
                join
            } else {
                point
            });
        }
        let curve = node(&mut graph, K::CurvePolyline);
        graph.connect(joined.unwrap(), curve, "points").unwrap();
        let divide = node(&mut graph, K::CurveDivideDistance);
        graph
            .node_mut(divide)
            .unwrap()
            .params
            .insert("distance".into(), 1.);
        graph.connect(curve, divide, "curve").unwrap();
        check.push((divide, expected_x));
    }
    let stored = serde_json::to_vec(&Project::new("Chord crossing QA", graph)).unwrap();
    let graph = decode_project(&stored).unwrap().graph;
    let eval = Evaluator::default().evaluate(&graph, &|| false);
    for (divide, expected_x) in check {
        let tree = eval.outputs[&divide].as_ref().unwrap();
        assert_eq!(tree.branches.len(), 1);
        assert_path(&tree.branches[&vec![0]], &expected_x);
    }
}

#[test]
fn ordinary_chords_and_shorter_than_target_are_unchanged() {
    for (path, expected_x) in [
        (vec![0., 0.9, 1.1, 2.5], vec![0., 1., 2.]),
        (vec![0., 0.4, 0.6], vec![0.]),
        (vec![0., 1., 2.], vec![0., 1., 2.]),
    ] {
        let curve = Value::Curve(Arc::new(Curve {
            points: path.into_iter().map(|x| [x, 4., -3.]).collect(),
            closed: false,
            geometry: None,
        }));
        let result = run_item(
            K::CurveDivideDistance,
            &[&curve, &Value::Number(1.)],
            &|| false,
        )
        .unwrap();
        assert_path(&result, &expected_x);
    }
}
