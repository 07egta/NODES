//! Registry and graph checks for the nodes reworked from closed PRs #50, #7 and #9.
use nodes::engine::Evaluator;
use nodes::gh_extra::run_item;
use nodes::model::{Curve, Graph, NodeId, NodeKind as K, Tree, Value};
use nodes::persistence::{Project, decode_project};
use std::sync::Arc;

fn add(graph: &mut Graph, kind: K) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn set(graph: &mut Graph, id: NodeId, key: &str, value: f64) {
    graph.node_mut(id).unwrap().params.insert(key.into(), value);
}

fn values(tree: &Tree) -> Vec<Value> {
    tree.branches.values().flatten().cloned().collect()
}

#[test]
fn ids_are_snake_case_and_registered() {
    for (kind, id) in [
        (K::PointBarycentric, "point_barycentric"),
        (K::BoxArray, "box_array"),
        (K::CurveCircleCircleXy, "curve_circle_circle_xy"),
        (K::MeshDeleteFaces, "mesh_delete_faces"),
        (K::MeshQuad, "mesh_quad"),
    ] {
        assert_eq!(serde_json::to_string(&kind).unwrap(), format!("\"{id}\""));
        assert!(K::all().contains(&kind));
        assert!(!kind.spec().description.is_empty());
    }
}

#[test]
fn quad_mesh_then_vertex_normals_in_a_graph() {
    let mut graph = Graph::default();
    let corners: Vec<NodeId> = (0..4).map(|_| add(&mut graph, K::Point)).collect();
    let quad = add(&mut graph, K::MeshQuad);
    for (k, (id, xy)) in corners
        .iter()
        .zip([[0., 0.], [4., 0.], [4., 4.], [0., 4.]])
        .enumerate()
    {
        set(&mut graph, *id, "x", xy[0]);
        set(&mut graph, *id, "y", xy[1]);
        set(&mut graph, *id, "z", 0.);
        graph.connect(*id, quad, ["a", "b", "c", "d"][k]).unwrap();
    }
    let normals = add(&mut graph, K::MeshVertexNormals);
    graph.connect(quad, normals, "mesh").unwrap();
    let result = Evaluator::default().evaluate(&graph, &|| false);
    let out = values(result.outputs[&normals].as_ref().unwrap());
    assert_eq!(out.len(), 4);
    assert!(out.iter().all(|v| *v == Value::Point([0., 0., 1.])));
}

fn node(graph: &mut Graph, kind: K) -> NodeId {
    graph.add(kind, [0.; 2]).unwrap()
}

#[test]
fn saved_square_keeps_xy_orientation_after_translation_and_reverse() {
    let mut g = Graph::default();
    let mut combined = None;
    for [x, y] in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]] {
        let id = node(&mut g, K::Point);
        let p = &mut g.node_mut(id).unwrap().params;
        p.insert("x".into(), x);
        p.insert("y".into(), y);
        combined = Some(if let Some(old) = combined {
            let join = node(&mut g, K::MergeTree);
            g.connect(old, join, "a").unwrap();
            g.connect(id, join, "b").unwrap();
            join
        } else {
            id
        });
    }
    let original = node(&mut g, K::CurvePolyline);
    g.connect(combined.unwrap(), original, "points").unwrap();
    g.node_mut(original)
        .unwrap()
        .params
        .insert("closed".into(), 1.);
    let mut moved = original;
    for _ in 0..20 {
        let step = node(&mut g, K::Move);
        let params = &mut g.node_mut(step).unwrap().params;
        params.insert("x".into(), 100000.);
        params.insert("y".into(), 100000.);
        g.connect(moved, step, "geometry").unwrap();
        moved = step;
    }
    let reversed = node(&mut g, K::CurveReverse);
    g.connect(moved, reversed, "curve").unwrap();
    let expected = [(original, 1.), (moved, 1.), (reversed, -1.)].map(|(curve, sign)| {
        let test = node(&mut g, K::CurveOrientationXy);
        g.connect(curve, test, "curve").unwrap();
        (test, sign)
    });
    let saved = serde_json::to_vec(&Project::new("Translated XY orientation", g)).unwrap();
    let graph = decode_project(&saved).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    for (id, sign) in expected {
        let branch = &result.outputs[&id].as_ref().unwrap().branches[&vec![0]];
        assert_eq!(branch, &[Value::Number(sign)]);
    }
}

fn orientation(points: Vec<[f64; 3]>) -> f64 {
    let value = Value::Curve(Arc::new(Curve {
        points,
        closed: true,
        geometry: None,
    }));
    run_item(K::CurveOrientationXy, &[&value], &|| false).unwrap()[0]
        .number()
        .unwrap()
}

#[test]
fn cyclic_start_does_not_matter_and_true_degeneracy_stays_zero() {
    let mut polygon = vec![
        [0., 0., 0.],
        [3., 0., 0.],
        [3., 2., 0.],
        [1., 1., 0.],
        [0., 2., 0.],
    ];
    for p in &mut polygon {
        p[0] += 2_000_000.;
        p[1] -= 2_000_000.;
    }
    for _ in 0..polygon.len() {
        assert_eq!(orientation(polygon.clone()), 1.);
        polygon.rotate_left(1);
    }
    assert_eq!(
        orientation(vec![
            [2_000_000., 2_000_000., 0.],
            [2_000_001., 2_000_001., 0.],
            [2_000_003., 2_000_003., 0.]
        ]),
        0.
    );
}
