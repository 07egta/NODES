use nodes::engine::Evaluator;
use nodes::model::{Curve, Graph, NodeId, NodeKind as K, Value};
use nodes::persistence::{Project, decode_project};
use std::f64::consts::{SQRT_2, TAU};
use std::sync::Arc;

fn add_node(g: &mut Graph, kind: K, params: &[(&str, f64)]) -> NodeId {
    let id = g.add(kind, [0.; 2]).unwrap();
    for &(key, value) in params {
        g.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    id
}

fn length_node(g: &mut Graph, source: NodeId) -> NodeId {
    let id = add_node(g, K::CurveLength, &[]);
    g.connect(source, id, "curve").unwrap();
    id
}

#[test]
fn saved_tween_factors_zero_and_one_keep_exact_source_circles() {
    let mut g = Graph::default();
    let a = add_node(&mut g, K::Circle, &[("radius", 20.), ("segments", 64.)]);
    let b = add_node(&mut g, K::Circle, &[("radius", 40.), ("segments", 48.)]);
    let lengths = [length_node(&mut g, a), length_node(&mut g, b)];
    let mut cases = Vec::new();
    for factor in [0., 0.5, 1.] {
        let target = add_node(
            &mut g,
            K::CurveTween,
            &[("factor", factor), ("samples", 4.)],
        );
        g.connect(a, target, "a").unwrap();
        g.connect(b, target, "b").unwrap();
        let length = length_node(&mut g, target);
        cases.push((factor, target, length));
    }
    let data = serde_json::to_vec(&Project::new("CurveTween exact endpoints", g)).unwrap();
    let graph = decode_project(&data).unwrap().graph;
    let r = Evaluator::default().evaluate(&graph, &|| false);
    let get = |id| &r.outputs[&id].as_ref().unwrap().branches[&vec![0]][0];
    for (factor, target, length) in cases {
        let (expected, source) = match factor {
            0. => (20. * TAU, Some((a, lengths[0]))),
            1. => (40. * TAU, Some((b, lengths[1]))),
            _ => (4. * 30. * SQRT_2, None),
        };
        let measured = get(length).number().unwrap();
        assert!(
            (measured - expected).abs() < 1e-8,
            "{measured} != {expected}"
        );
        let Value::Curve(actual) = get(target) else {
            panic!("expected one curve");
        };
        if let Some((src, source_length)) = source {
            assert_eq!(measured, get(source_length).number().unwrap());
            let Value::Curve(original) = get(src) else {
                panic!("expected source curve");
            };
            assert!(Arc::ptr_eq(actual, original));
        } else {
            assert_eq!(actual.points.len(), 4);
        }
        assert!(actual.closed);
    }
}

#[test]
fn open_closed_incompatibility_is_checked_even_at_blend_boundaries() {
    let shape = |closed| {
        Value::Curve(Arc::new(Curve {
            points: vec![[0., 0., 0.], [10., 0., 0.], [10., 10., 0.]],
            closed,
            geometry: None,
        }))
    };
    let open = shape(false);
    let closed = shape(true);
    for factor in [0., 0.5, 1.] {
        let err = nodes::gh_curve_surface::run_item(
            K::CurveTween,
            &[&open, &closed, &Value::Number(factor), &Value::Number(4.)],
            &|| false,
        )
        .unwrap_err();
        assert!(err.contains("両方とも"));
    }
}
