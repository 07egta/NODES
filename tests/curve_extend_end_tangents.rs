use nodes::engine::Evaluator;
use nodes::model::{Curve, Graph, NodeId, NodeKind as K, Value};
use nodes::persistence::{Project, decode_project};
use std::sync::Arc;

fn add_node(g: &mut Graph, kind: K, params: &[(&str, f64)]) -> NodeId {
    let id = g.add(kind, [0.; 2]).unwrap();
    for &(key, value) in params {
        g.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    id
}

fn validate(p: [f64; 3], expected: [f64; 3]) {
    for (axis, (value, want)) in p.into_iter().zip(expected).enumerate() {
        assert!(
            (value - want).abs() < 1e-10,
            "axis {axis}: {value} != {want}"
        );
    }
}

#[test]
fn saved_quarter_arc_extends_tangent_at_both_ends_in_either_direction() {
    let mut g = Graph::default();
    let center = add_node(&mut g, K::Point, &[]);
    let arc = add_node(
        &mut g,
        K::CurveArc,
        &[("radius", 20.), ("start", 0.), ("sweep", 90.)],
    );
    g.connect(center, arc, "center").unwrap();
    let reverse = add_node(&mut g, K::CurveReverse, &[]);
    g.connect(arc, reverse, "curve").unwrap();
    let mut targets = Vec::new();
    for (src, ext, expected) in [
        (arc, [10., 10.], [[20., -10., 0.], [-10., 20., 0.]]),
        (reverse, [10., 10.], [[-10., 20., 0.], [20., -10., 0.]]),
        (arc, [0., 10.], [[20., 0., 0.], [-10., 20., 0.]]),
    ] {
        let extend = add_node(
            &mut g,
            K::CurveExtend,
            &[("start", ext[0]), ("end", ext[1])],
        );
        g.connect(src, extend, "curve").unwrap();
        let start = add_node(&mut g, K::CurveStart, &[]);
        let end = add_node(&mut g, K::CurveEnd, &[]);
        g.connect(extend, start, "curve").unwrap();
        g.connect(extend, end, "curve").unwrap();
        targets.push((src, ext, [start, end], expected));
    }
    let data = serde_json::to_vec(&Project::new("Arc tangent extension QA", g)).unwrap();
    let graph = decode_project(&data).unwrap().graph;
    let r = Evaluator::default().evaluate(&graph, &|| false);
    for (_, _, ids, expected) in targets {
        for (id, wanted) in ids.into_iter().zip(expected) {
            let pts = &r.outputs[&id].as_ref().unwrap().branches[&vec![0]];
            let [Value::Point(actual)] = pts.as_slice() else {
                panic!("expected one endpoint");
            };
            validate(*actual, wanted);
        }
    }
}

#[test]
fn plain_bent_polyline_extends_along_its_first_and_last_edges() {
    let input = Value::Curve(Arc::new(Curve {
        points: vec![[0., 0., 0.], [10., 0., 0.], [10., 5., 0.]],
        closed: false,
        geometry: None,
    }));
    let values = nodes::gh_curve_surface::run_item(
        K::CurveExtend,
        &[&input, &Value::Number(2.), &Value::Number(3.)],
        &|| false,
    )
    .unwrap();
    let [Value::Curve(curve)] = values.as_slice() else {
        panic!("expected one curve");
    };
    assert!(!curve.closed);
    assert_eq!(
        curve.points,
        [
            [-2., 0., 0.],
            [0., 0., 0.],
            [10., 0., 0.],
            [10., 5., 0.],
            [10., 8., 0.]
        ]
    );
}
