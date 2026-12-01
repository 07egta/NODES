use nodes::engine::{Evaluation, Evaluator};
use nodes::gh_curve_surface::run_item;
use nodes::model::{Curve, Graph, NodeId, NodeKind as K, Value};
use nodes::persistence::{Project, decode_project};
use std::sync::Arc;

fn node(graph: &mut Graph, kind: K) -> NodeId {
    graph.add(kind, [0.; 2]).unwrap()
}

fn stored_line(graph: &mut Graph, a: [f64; 3], b: [f64; 3]) -> NodeId {
    let ends = [a, b].map(|p| {
        let id = node(graph, K::Point);
        for (key, val) in ["x", "y", "z"].into_iter().zip(p) {
            graph.node_mut(id).unwrap().params.insert(key.into(), val);
        }
        id
    });
    let line = node(graph, K::CurveLine);
    graph.connect(ends[0], line, "a").unwrap();
    graph.connect(ends[1], line, "b").unwrap();
    line
}

fn values(result: &Evaluation, id: NodeId) -> &[Value] {
    &result.outputs[&id].as_ref().unwrap().branches[&vec![0]]
}

fn near(p: &Value, expected: [f64; 3]) {
    let Value::Point(actual) = p else {
        panic!("expected a point")
    };
    for (a, b) in actual.into_iter().zip(expected) {
        assert!((a - b).abs() < 1e-9, "{actual:?} vs {expected:?}");
    }
}

#[test]
fn saved_graph_finds_shallow_crossing_in_both_directions() {
    let mut graph = Graph::default();
    let axis = stored_line(&mut graph, [-10000., 0., 0.], [10000., 0., 0.]);
    let mut cases = Vec::new();
    for (z, reversed, swap) in [(0., false, false), (0., true, true), (0.02, true, false)] {
        let mut p = [[-10000., -0.001, z], [10000., 0.001, z]];
        if reversed {
            p.reverse();
        }
        let line = stored_line(&mut graph, p[0], p[1]);
        let d = node(&mut graph, K::CurveDistance);
        let xy = node(&mut graph, K::CurveNearestPoints);
        let sources = if swap { [line, axis] } else { [axis, line] };
        for out in [d, xy] {
            graph.connect(sources[0], out, "a").unwrap();
            graph.connect(sources[1], out, "b").unwrap();
        }
        cases.push((z, swap, d, xy));
    }
    let saved = serde_json::to_vec(&Project::new("Shallow crossing", graph)).unwrap();
    let graph = decode_project(&saved).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    for (z, swap, d, xy) in cases {
        let distance = values(&result, d);
        let pair = values(&result, xy);
        assert!((distance[0].number().unwrap() - z).abs() < 1e-12);
        assert_eq!(pair.len(), 2);
        let z_ab = if swap { [z, 0.] } else { [0., z] };
        near(&pair[0], [0., 0., z_ab[0]]);
        near(&pair[1], [0., 0., z_ab[1]]);
    }
}

#[test]
fn exact_parallel_and_near_parallel_outside_crossing_remain_separated() {
    let line = |p, q| {
        Value::Curve(Arc::new(Curve {
            points: vec![p, q],
            closed: false,
            geometry: None,
        }))
    };
    let a = line([-10000., 0., 0.], [10000., 0., 0.]);
    for (b, expected) in [
        (line([-10000., 0.002, 0.], [10000., 0.002, 0.]), 0.002),
        (line([-10000., 0.001, 0.], [10000., 0.003, 0.]), 0.001),
    ] {
        let d = run_item(K::CurveDistance, &[&a, &b], &|| false).unwrap();
        assert!((d[0].number().unwrap() - expected).abs() < 1e-12);
    }
}
