use nodes::engine::Evaluator;
use nodes::gh_curve_surface::run_item;
use nodes::model::{Curve, Graph, NodeId, NodeKind as K, Value};
use nodes::persistence::{Project, decode_project};
use std::sync::Arc;

type Point = [f64; 3];
const WIRES: [[Point; 2]; 4] = [
    [[0., 0., 0.], [20., 0., 0.]],
    [[0., 12., 0.], [20., 12., 0.]],
    [[0., 0., 0.], [0., 12., 0.]],
    [[20., 0., 0.], [20., 12., 0.]],
];

fn project_wire(graph: &mut Graph, mut ends: [Point; 2], reverse: bool) -> NodeId {
    if reverse {
        ends.reverse();
    }
    let ids = ends.map(|p| {
        let id = graph.add(K::Point, [0.; 2]).unwrap();
        let params = &mut graph.node_mut(id).unwrap().params;
        for (key, value) in ["x", "y", "z"].into_iter().zip(p) {
            params.insert(key.into(), value);
        }
        id
    });
    let line = graph.add(K::CurveLine, [0.; 2]).unwrap();
    graph.connect(ids[0], line, "a").unwrap();
    graph.connect(ids[1], line, "b").unwrap();
    line
}

#[test]
fn reopened_rectangle_accepts_reversed_bottom_and_keeps_uv_orientation() {
    for mask in [0, 1, 15] {
        let mut graph = Graph::default();
        let surface = graph.add(K::SurfaceEdge, [0.; 2]).unwrap();
        for (i, key) in ["bottom", "top", "left", "right"].into_iter().enumerate() {
            let wire = project_wire(&mut graph, WIRES[i], mask & (1 << i) != 0);
            graph.connect(wire, surface, key).unwrap();
        }
        let point = graph.add(K::EvaluateSurface, [0.; 2]).unwrap();
        let params = &mut graph.node_mut(point).unwrap().params;
        params.insert("u".into(), 0.25);
        params.insert("v".into(), 0.75);
        graph.connect(surface, point, "surface").unwrap();
        let data = serde_json::to_vec(&Project::new("Reverse boundary QA", graph)).unwrap();
        let graph = decode_project(&data).unwrap().graph;
        let eval = Evaluator::default().evaluate(&graph, &|| false);
        let actual = &eval.outputs[&point].as_ref().unwrap().branches[&vec![0]][0];
        assert_eq!(actual, &Value::Point([5., 9., 0.]));
    }
}

fn curve(mut points: [Point; 2], reverse: bool) -> Value {
    if reverse {
        points.reverse();
    }
    Value::Curve(Arc::new(Curve {
        points: points.to_vec(),
        closed: false,
        geometry: None,
    }))
}

fn patch(wires: &[Value; 4]) -> Result<Vec<Value>, String> {
    run_item(
        K::SurfaceEdge,
        &[
            &wires[0],
            &wires[1],
            &wires[2],
            &wires[3],
            &Value::Number(4.),
            &Value::Number(0.1),
        ],
        &|| false,
    )
}

#[test]
fn all_direction_combinations_work_but_genuine_gaps_still_fail() {
    for mask in 0..16 {
        let wires = std::array::from_fn(|i| curve(WIRES[i], mask & (1 << i) != 0));
        let result = patch(&wires).unwrap();
        let Value::Surface(s) = &result[0] else {
            panic!("expected surface")
        };
        assert_eq!(s.geometry().evaluate(0., 0.).unwrap().point, [0.; 3]);
        assert_eq!(s.geometry().evaluate(1., 1.).unwrap().point, [20., 12., 0.]);
    }
    let mut broken = WIRES;
    broken[3][1][1] = 10.;
    for mask in 0..16 {
        let gaps = std::array::from_fn(|i| curve(broken[i], mask & (1 << i) != 0));
        assert!(patch(&gaps).is_err());
    }
}
