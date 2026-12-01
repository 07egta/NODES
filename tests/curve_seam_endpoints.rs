use nodes::engine::Evaluator;
use nodes::gh_curve_surface::run_item;
use nodes::model::{Curve, Graph, NodeId, NodeKind as K, Value};
use nodes::persistence::{Project, decode_project};
use std::sync::Arc;

fn node(graph: &mut Graph, kind: K) -> NodeId {
    graph.add(kind, [0.; 2]).unwrap()
}

fn item(result: &nodes::engine::Evaluation, id: NodeId) -> &Value {
    result.outputs[&id]
        .as_ref()
        .unwrap()
        .branches
        .values()
        .flatten()
        .next()
        .unwrap()
}

#[test]
fn closed_seam_endpoints_preserve_exact_curve_after_serialization() {
    let mut graph = Graph::default();
    let circle = node(&mut graph, K::Circle);
    graph
        .node_mut(circle)
        .unwrap()
        .params
        .insert("radius".into(), 5.);
    let mut cases = Vec::new();
    for position in [0., -0., 1., 0.25] {
        let seam = node(&mut graph, K::CurveSeam);
        graph.connect(circle, seam, "curve").unwrap();
        graph
            .node_mut(seam)
            .unwrap()
            .params
            .insert("position".into(), position);
        let degree = node(&mut graph, K::CurveDegree);
        graph.connect(seam, degree, "curve").unwrap();
        let length = node(&mut graph, K::CurveLength);
        graph.connect(seam, length, "curve").unwrap();
        cases.push((position, seam, degree, length));
    }
    let saved = serde_json::to_vec(&Project::new("Exact seam QA", graph)).unwrap();
    let graph = decode_project(&saved).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    let Value::Curve(original) = item(&result, circle) else {
        panic!("expected circle")
    };
    for (position, seam, degree, length) in cases {
        let Value::Curve(curve) = item(&result, seam) else {
            panic!("expected a curve")
        };
        let measured_degree = item(&result, degree).number().unwrap();
        let measured_length = item(&result, length).number().unwrap();
        if position == 0. || position == 1. {
            assert_eq!(measured_degree, 2.);
            assert!((measured_length - 5. * std::f64::consts::TAU).abs() < 1e-8);
            assert!(Arc::ptr_eq(curve, original));
        } else {
            assert_eq!(measured_degree, 1.);
            assert!((measured_length - 5. * std::f64::consts::TAU).abs() < 0.001);
            assert!(curve.points[0][0].abs() < 1e-8);
            assert!((curve.points[0][1] - 5.).abs() < 1e-8);
        }
    }
}

#[test]
fn open_curve_is_still_rejected_at_both_endpoints() {
    let open = Value::Curve(Arc::new(Curve {
        points: vec![[0., 0., 0.], [3., 0., 0.]],
        closed: false,
        geometry: None,
    }));
    for p in [0., 1.] {
        assert!(run_item(K::CurveSeam, &[&open, &Value::Number(p)], &|| false).is_err());
    }
}
