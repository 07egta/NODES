use nodes::engine::{Evaluation, Evaluator};
use nodes::gh_curve_surface::run_item;
use nodes::model::{Curve, Graph, NodeId, NodeKind as K, Value};
use nodes::persistence::{Project, decode_project};
use std::sync::Arc;

fn node(graph: &mut Graph, kind: K) -> NodeId {
    graph.add(kind, [0.; 2]).unwrap()
}

fn get(result: &Evaluation, id: NodeId) -> &Value {
    result.outputs[&id]
        .as_ref()
        .unwrap()
        .branches
        .get(&vec![0])
        .unwrap()
        .first()
        .unwrap()
}

#[test]
fn open_polyline_with_only_pinned_ends_still_returns_a_curve() {
    for (points, expected_length) in [
        (vec![[0., 0.], [0.5, 0.]], 0.5),
        (vec![[0., 0.], [0.2, 0.1], [0.5, 0.1], [0.7, 0.]], 0.7),
    ] {
        let mut graph = Graph::default();
        let mut combined = None;
        for [x, y] in points {
            let p = node(&mut graph, K::Point);
            let params = &mut graph.node_mut(p).unwrap().params;
            params.insert("x".into(), x);
            params.insert("y".into(), y);
            combined = Some(if let Some(a) = combined {
                let merged = node(&mut graph, K::MergeTree);
                graph.connect(a, merged, "a").unwrap();
                graph.connect(p, merged, "b").unwrap();
                merged
            } else {
                p
            });
        }
        let curve = node(&mut graph, K::CurvePolyline);
        graph.connect(combined.unwrap(), curve, "points").unwrap();
        let collapse = node(&mut graph, K::PolylineCollapse);
        graph.connect(curve, collapse, "curve").unwrap();
        let begin = node(&mut graph, K::CurveStart);
        let end = node(&mut graph, K::CurveEnd);
        let length = node(&mut graph, K::CurveLength);
        for output in [begin, end, length] {
            graph.connect(collapse, output, "curve").unwrap();
        }

        let saved = serde_json::to_vec(&Project::new("Pinned endpoints", graph)).unwrap();
        let restored = decode_project(&saved).unwrap();
        let result = Evaluator::default().evaluate(&restored.graph, &|| false);
        let Value::Curve(c) = get(&result, collapse) else {
            panic!("expected curve")
        };
        assert!(!c.closed);
        assert_eq!(c.points, [[0., 0., 0.], [expected_length, 0., 0.]]);
        assert_eq!(get(&result, begin), &Value::Point([0.; 3]));
        assert_eq!(get(&result, end), &Value::Point([expected_length, 0., 0.]));
        assert!((get(&result, length).number().unwrap() - expected_length).abs() < 1e-12);
    }
}

#[test]
fn collapse_keeps_other_open_and_closed_behavior() {
    for (points, closed, expected) in [
        (
            vec![[0., 0., 0.], [0.2, 0., 0.], [2., 1., 0.], [2.1, 1., 0.]],
            false,
            vec![[0., 0., 0.], [2.1, 1., 0.]],
        ),
        (
            vec![[0., 0., 0.], [2., 0., 0.], [2., 2., 0.], [0., 2., 0.]],
            true,
            vec![[0., 0., 0.], [2., 0., 0.], [2., 2., 0.], [0., 2., 0.]],
        ),
    ] {
        let curve = Value::Curve(Arc::new(Curve {
            points,
            closed,
            geometry: None,
        }));
        let result = run_item(K::PolylineCollapse, &[&curve, &Value::Number(1.)], &|| {
            false
        })
        .unwrap();
        let Value::Curve(curve) = &result[0] else {
            panic!("expected curve")
        };
        assert_eq!(curve.closed, closed);
        assert_eq!(curve.points, expected);
    }
}
