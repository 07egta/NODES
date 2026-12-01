use nodes::engine::Evaluator;
use nodes::gh_curve_surface::run_item;
use nodes::model::{Curve, Graph, NodeId, NodeKind as K, Tree, Value};
use nodes::persistence::{Project, decode_project};
use std::sync::Arc;

fn node(graph: &mut Graph, kind: K) -> NodeId {
    graph.add(kind, [0.; 2]).unwrap()
}

fn points(values: &[Value]) -> Vec<[f64; 3]> {
    values
        .iter()
        .map(|v| match v {
            Value::Point(p) => *p,
            _ => panic!("unexpected {v:?}"),
        })
        .collect()
}

fn contact(path: &[[f64; 3]], closed: bool) -> Vec<[f64; 3]> {
    let c = Value::Curve(Arc::new(Curve {
        points: path.to_vec(),
        closed,
        geometry: None,
    }));
    let args = [&c, &Value::Number(0.), &Value::Number(0.)];
    points(&run_item(K::CurvePlaneIntersect, &args, &|| false).unwrap())
}

#[test]
fn contacts_are_ordered_and_not_side_dependent() {
    let p = [0., 1., 0.];
    for sign in [-1., 1.] {
        let a = [sign, 0., 0.];
        let b = [sign, 2., 0.];
        assert_eq!(contact(&[a, p, b], false), [p]);
        assert_eq!(contact(&[a, p], false), [p]);
        assert_eq!(contact(&[p, a], false), [p]);
        assert_eq!(contact(&[p, a, b], true), [p]);
        // Same spatial point can be visited again at another curve parameter.
        assert_eq!(contact(&[a, p, b, p], false), [p, p]);
    }

    assert_eq!(
        contact(&[[-2., 0., 0.], [2., 6., 0.], [-2., 8., 0.]], false),
        [[0., 3., 0.], [0., 7., 0.]]
    );
    let q = [0., 2., 0.];
    assert_eq!(contact(&[[-1., 0., 0.], p, q, [1., 3., 0.]], false), [p, q]);
    assert!(contact(&[p, q], false).is_empty());
}

#[test]
fn saved_graph_returns_one_point_for_either_tangent_side() {
    for sign in [-1., 1.] {
        let mut graph = Graph::default();
        let ids = [sign, 0., sign].map(|x| {
            let id = node(&mut graph, K::Point);
            graph.node_mut(id).unwrap().params.insert("x".into(), x);
            id
        });
        for (id, y) in ids.into_iter().zip([0., 1., 2.]) {
            graph.node_mut(id).unwrap().params.insert("y".into(), y);
        }
        let merge = node(&mut graph, K::MergeTree);
        graph.connect(ids[0], merge, "a").unwrap();
        graph.connect(ids[1], merge, "b").unwrap();
        let merged = node(&mut graph, K::MergeTree);
        graph.connect(merge, merged, "a").unwrap();
        graph.connect(ids[2], merged, "b").unwrap();
        let curve = node(&mut graph, K::CurvePolyline);
        graph.connect(merged, curve, "points").unwrap();
        let hit = node(&mut graph, K::CurvePlaneIntersect);
        graph
            .node_mut(hit)
            .unwrap()
            .params
            .insert("axis".into(), 0.);
        graph.connect(curve, hit, "curve").unwrap();
        let project = Project::new("Curve plane tangent QA", graph);
        let stored = serde_json::to_vec(&project).unwrap();
        let graph = decode_project(&stored).unwrap().graph;
        let result = Evaluator::default().evaluate(&graph, &|| false);
        let point_tree: &Tree = result.outputs[&hit].as_ref().unwrap();
        assert_eq!(point_tree.branches.len(), 1);
        assert_eq!(points(&point_tree.branches[&vec![0]]), [[0., 1., 0.]]);
    }
}
