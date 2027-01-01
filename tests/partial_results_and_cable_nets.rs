//! Division that keeps its valid items, and line networks in equilibrium. Expected values are
//! observed Grasshopper output or closed-form statics, not output of this implementation.
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Curve, Graph, NodeId, NodeKind, Tree, Value};
use std::sync::Arc;

fn numbers(items: &[f64]) -> Vec<Value> {
    items.iter().copied().map(Value::Number).collect()
}

fn source(graph: &mut Graph, kind: NodeKind, values: Vec<Value>) -> NodeId {
    let id = graph.add(kind, [0.; 2]).unwrap();
    let tree = Tree {
        branches: [(vec![0], values)].into(),
    };
    graph.bake_node(id, &tree).unwrap();
    id
}

fn evaluate(graph: &Graph) -> Evaluation {
    Evaluator::default().evaluate(graph, &|| false)
}

fn branch(evaluation: &Evaluation, id: NodeId) -> Vec<Value> {
    evaluation.outputs[&id].as_ref().unwrap().branches[&vec![0]].clone()
}

#[test]
fn division_by_zero_leaves_a_null_and_keeps_the_rest() {
    // Grasshopper 1 (Rhino 9 Evaluation, 2026-12-31): [1] / [2, 0, 4] = [0.5, <null>, 0.25].
    let mut graph = Graph::default();
    let a = source(&mut graph, NodeKind::Number, numbers(&[1.]));
    let b = source(&mut graph, NodeKind::Number, numbers(&[2., 0., 4.]));
    let divide = graph.add(NodeKind::Divide, [0.; 2]).unwrap();
    graph.connect(a, divide, "a").unwrap();
    graph.connect(b, divide, "b").unwrap();
    let add = graph.add(NodeKind::Add, [0.; 2]).unwrap();
    graph.connect(divide, add, "a").unwrap();
    graph.connect(a, add, "b").unwrap();

    let mut evaluator = Evaluator::default();
    for _ in 0..2 {
        let result = evaluator.evaluate(&graph, &|| false);
        let expected = [Value::Number(0.5), Value::Null, Value::Number(0.25)];
        assert_eq!(branch(&result, divide), expected);
        let later = [Value::Number(1.5), Value::Null, Value::Number(1.25)];
        assert_eq!(branch(&result, add), later);
        // Also on the second, cached pass.
        assert_eq!(result.warnings.keys().collect::<Vec<_>>(), [&divide]);
        assert!(result.warnings[&divide].starts_with("1 個"));
        assert!(result.warnings[&divide].contains("[1]"));
    }

    // Halving the result loses nothing more, so only the first division reports.
    let half = graph.add(NodeKind::Divide, [0.; 2]).unwrap();
    graph.connect(divide, half, "a").unwrap();
    let node = graph.node_mut(half).unwrap();
    node.params.insert("b".into(), 2.);
    let result = evaluate(&graph);
    let expected = [Value::Number(0.25), Value::Null, Value::Number(0.125)];
    assert_eq!(branch(&result, half), expected);
    assert_eq!(result.warnings.keys().collect::<Vec<_>>(), [&divide]);
}

#[test]
fn division_with_no_valid_item_is_still_an_error() {
    for divisors in [vec![0.], vec![0., -0.]] {
        let mut graph = Graph::default();
        let b = source(&mut graph, NodeKind::Number, numbers(&divisors));
        let divide = graph.add(NodeKind::Divide, [0.; 2]).unwrap();
        graph.connect(b, divide, "b").unwrap();
        let result = evaluate(&graph);
        assert!(result.outputs[&divide].is_err());
        assert!(result.warnings.is_empty());
    }
}

fn lines(graph: &mut Graph, points: &[[f64; 3]]) -> NodeId {
    let values = points
        .windows(2)
        .map(|pair| {
            Value::Curve(Arc::new(Curve {
                points: pair.to_vec(),
                closed: false,
                geometry: None,
            }))
        })
        .collect();
    source(graph, NodeKind::Polyline, values)
}

fn net(kind: NodeKind, points: &[[f64; 3]], settings: &[(&str, f64)]) -> Vec<Value> {
    let mut graph = Graph::default();
    let line = lines(&mut graph, points);
    let ends = vec![
        Value::Point(points[0]),
        Value::Point(points[points.len() - 1]),
    ];
    let anchors = source(&mut graph, NodeKind::Point, ends);
    let id = graph.add(kind, [0.; 2]).unwrap();
    graph.connect(line, id, "lines").unwrap();
    graph.connect(anchors, id, "anchors").unwrap();
    for (key, value) in settings {
        graph
            .node_mut(id)
            .unwrap()
            .params
            .insert((*key).into(), *value);
    }
    let result = evaluate(&graph);
    if let Err(error) = &result.outputs[&id] {
        panic!("{error}");
    }
    branch(&result, id)
}

#[test]
fn force_density_of_a_loaded_chain_is_a_parabola() {
    // q (z[i-1] - 2 z[i] + z[i+1]) = p with q = 2, p = 1 gives z[i] = -p i (n - i) / (2 q).
    let points: Vec<_> = (0..=6).map(|i| [f64::from(i) * 10., 0., 0.]).collect();
    let made = net(
        NodeKind::NetForceDensity,
        &points,
        &[("load", 1.), ("density", 2.)],
    );
    assert_eq!(made.len(), 6);
    for (index, value) in made.iter().enumerate() {
        let Value::Curve(curve) = value else {
            panic!("curve expected");
        };
        for (i, point) in [index, index + 1].into_iter().zip(&curve.points) {
            let i = i as f64;
            assert!((point[0] - i * 10.).abs() < 1e-6);
            assert!((point[2] + i * (6. - i) / 4.).abs() < 1e-6, "{point:?}");
        }
    }
}

#[test]
fn cable_forces_carry_the_load() {
    // One weight P on two equal cables: 2 N sin(angle) = P, with the relaxed shape's angle.
    let points = [[-10., 0., 0.], [0., 0., -1.], [10., 0., 0.]];
    let settings = [("load", 6.), ("stiffness", 500.), ("tolerance", 1e-8)];
    let shape = net(NodeKind::NetRelax, &points, &settings);
    let forces = net(NodeKind::NetForces, &points, &settings);
    let Value::Curve(curve) = &shape[0] else {
        panic!("curve expected");
    };
    let [a, b] = [curve.points[0], curve.points[1]];
    let length = ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
    let rest = 101_f64.sqrt();
    let expected = 500. * (length - rest) / rest;
    for force in &forces {
        let force = force.number().unwrap();
        assert!((force - expected).abs() < 1e-3, "{force} {expected}");
        assert!((2. * force * (a[2] - b[2]) / length - 6.).abs() < 1e-3);
    }
}

#[test]
fn saddle_panels_become_flat_and_stay_joined() {
    // z = x y / 40 on a 3 x 3 grid: every quad is twisted, all by the same amount.
    let at = |i: i32, j: i32| {
        let (x, y) = (f64::from(i) * 10., f64::from(j) * 10.);
        [x, y, x * y / 40.]
    };
    let mut panels = Vec::new();
    for i in 0..3 {
        for j in 0..3 {
            panels.push(Value::Curve(Arc::new(Curve {
                points: vec![at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)],
                closed: true,
                geometry: None,
            })));
        }
    }
    let mut graph = Graph::default();
    let input = source(&mut graph, NodeKind::Polyline, panels);
    let anchor = source(&mut graph, NodeKind::Point, vec![Value::Point(at(0, 0))]);
    let id = graph.add(NodeKind::PanelPlanarize, [0.; 2]).unwrap();
    graph.connect(input, id, "panels").unwrap();
    graph.connect(anchor, id, "anchors").unwrap();
    let result = evaluate(&graph);
    if let Err(error) = &result.outputs[&id] {
        panic!("{error}");
    }
    let made: Vec<_> = branch(&result, id)
        .iter()
        .map(|value| match value {
            Value::Curve(curve) => curve.points.clone(),
            _ => panic!("curve expected"),
        })
        .collect();
    assert_eq!(made.len(), 9);
    for quad in &made {
        // The distance between the diagonals of a quad is 0 exactly when it is flat, and at most
        // twice the largest distance to its best plane.
        let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        let (d, e, f) = (
            sub(quad[2], quad[0]),
            sub(quad[3], quad[1]),
            sub(quad[1], quad[0]),
        );
        let n = [
            d[1] * e[2] - d[2] * e[1],
            d[2] * e[0] - d[0] * e[2],
            d[0] * e[1] - d[1] * e[0],
        ];
        let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        let gap = (n[0] * f[0] + n[1] * f[1] + n[2] * f[2]).abs() / length;
        assert!(gap <= 0.02 + 1e-9, "{gap}");
    }
    // Panels 0 and 1 share an edge; the anchored corner does not move.
    assert_eq!((made[0][3], made[0][2]), (made[1][0], made[1][1]));
    assert_eq!(made[0][0], at(0, 0));
}

#[test]
fn a_cluster_reports_the_division_inside_it() {
    let mut graph = Graph::default();
    let b = source(&mut graph, NodeKind::Number, numbers(&[2., 0.]));
    let divide = graph.add(NodeKind::Divide, [0.; 2]).unwrap();
    graph.connect(b, divide, "b").unwrap();
    let outer = nodes::cluster::group_nodes(&mut graph, &[divide], "割合").unwrap();
    let result = evaluate(&graph);
    assert!(matches!(branch(&result, outer)[1], Value::Null));
    assert!(result.warnings.contains_key(&outer));
}

#[test]
fn nets_keep_closed_lines_and_accept_an_empty_list() {
    let triangle = Value::Curve(Arc::new(Curve {
        points: vec![[0.; 3], [10., 0., 0.], [0., 10., 0.]],
        closed: true,
        geometry: None,
    }));
    for (lines, count) in [(vec![triangle], 1), (vec![], 0)] {
        let mut graph = Graph::default();
        let line = source(&mut graph, NodeKind::Polyline, lines);
        let anchor = source(&mut graph, NodeKind::Point, vec![Value::Point([0.; 3])]);
        let id = graph.add(NodeKind::NetForceDensity, [0.; 2]).unwrap();
        graph.connect(line, id, "lines").unwrap();
        graph.connect(anchor, id, "anchors").unwrap();
        let made = branch(&evaluate(&graph), id);
        assert_eq!(made.len(), count);
        for value in &made {
            assert!(
                matches!(value, Value::Curve(curve) if curve.closed && curve.points.len() == 3)
            );
        }
    }
}
