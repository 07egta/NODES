use nodes::{
    engine::Evaluator,
    gh2_quaternion::run_list,
    model::{Graph, NodeKind as K, Value},
    node_access::{InputAccess, for_input},
    persistence::{Project, decode_project},
};
use std::f64::consts::PI;

fn numbers(values: &[f64]) -> Vec<Value> {
    values.iter().copied().map(Value::Number).collect()
}

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-12, "{actual} != {expected}");
}

#[test]
fn normalisation_inverse_and_degenerate_inputs() {
    let q = numbers(&[2., 0., 0., 2.]);
    let unit = run_list(K::Gh2QuaternionUnitise, &[&q], &|| false).unwrap();
    close(unit[0].number().unwrap(), 0.5_f64.sqrt());
    close(unit[3].number().unwrap(), 0.5_f64.sqrt());
    let inv = run_list(K::Gh2QuaternionInverse, &[&q], &|| false).unwrap();
    close(inv[0].number().unwrap(), 0.25);
    close(inv[3].number().unwrap(), -0.25);
    for scale in [1e-300, 1e300] {
        let huge = numbers(&[scale, 0., 0., scale]);
        let unit = run_list(K::Gh2QuaternionUnitise, &[&huge], &|| false).unwrap();
        close(unit[0].number().unwrap(), 0.5_f64.sqrt());
    }
    for bad in [
        numbers(&[0., 0., 0., 0.]),
        numbers(&[1., 2., 3.]),
        numbers(&[f64::INFINITY, 0., 0., 0.]),
    ] {
        assert!(run_list(K::Gh2QuaternionUnitise, &[&bad], &|| false).is_err());
        assert!(run_list(K::Gh2QuaternionInverse, &[&bad], &|| false).is_err());
    }
}

#[test]
fn interpolation_distance_and_rotation_have_independent_expected_values() {
    let a = numbers(&[1., 0., 0., 0.]);
    let b = numbers(&[0., 0., 0., 1.]);
    let negative_a = numbers(&[-1., 0., 0., 0.]);
    let t = numbers(&[0.5]);
    let q = run_list(K::Gh2QuaternionSlerp, &[&a, &b, &t], &|| false).unwrap();
    let distance = run_list(K::Gh2QuaternionDistance, &[&a, &q], &|| false).unwrap();
    close(distance[0].number().unwrap(), PI / 2.);
    let points = [Value::Point([2., 0., 3.]), Value::Point([0., 0., 0.])];
    let out = run_list(K::Gh2QuaternionRotatePoints, &[&q, &points], &|| false).unwrap();
    let Value::Point(p) = &out[0] else {
        panic!("point expected")
    };
    close(p[0], 0.);
    close(p[1], 2.);
    close(p[2], 3.);
    assert_eq!(out[1], points[1]);
    for kind in [K::Gh2QuaternionSlerp, K::Gh2QuaternionNlerp] {
        let same = run_list(kind, &[&a, &negative_a, &t], &|| false).unwrap();
        let angle = run_list(K::Gh2QuaternionDistance, &[&a, &same], &|| false).unwrap();
        close(angle[0].number().unwrap(), 0.);
        assert!(run_list(kind, &[&a, &b, &numbers(&[1.1])], &|| false).is_err());
    }
    assert!(run_list(K::Gh2QuaternionRotatePoints, &[&q, &points], &|| true).is_err());
}

#[test]
fn graph_tree_access_and_project_round_trip() {
    let mut graph = Graph::default();
    let axis = graph.add(K::Point, [0., 0.]).unwrap();
    let q = graph.add(K::Gh2QuaternionAxisAngle, [1., 0.]).unwrap();
    let p = graph.add(K::Point, [0., 1.]).unwrap();
    let rotate = graph.add(K::Gh2QuaternionRotatePoints, [2., 0.]).unwrap();
    let graft = graph.add(K::Graft, [3., 0.]).unwrap();
    for (id, xyz) in [(axis, [0., 0., 1.]), (p, [2., 0., 3.])] {
        for (key, value) in ["x", "y", "z"].into_iter().zip(xyz) {
            graph.node_mut(id).unwrap().params.insert(key.into(), value);
        }
    }
    graph
        .node_mut(q)
        .unwrap()
        .params
        .insert("angle".into(), PI / 2.);
    graph.connect(axis, q, "axis").unwrap();
    graph.connect(q, rotate, "q").unwrap();
    graph.connect(p, graft, "geometry").unwrap();
    graph.connect(graft, rotate, "points").unwrap();
    assert_eq!(
        for_input(K::Gh2QuaternionAxisAngle, 0),
        Some(InputAccess::SingleItem)
    );
    assert_eq!(
        for_input(K::Gh2QuaternionRotatePoints, 1),
        Some(InputAccess::List)
    );
    let project = Project::new("Quaternion", graph);
    let restored = decode_project(&serde_json::to_vec(&project).unwrap()).unwrap();
    let mut evaluator = Evaluator::default();
    let first = evaluator.evaluate(&restored.graph, &|| false);
    let second = evaluator.evaluate(&restored.graph, &|| false);
    let first = first.outputs[&rotate].as_ref().unwrap();
    let second = second.outputs[&rotate].as_ref().unwrap();
    assert_eq!(first, second);
    let Value::Point(p) = &first.branches[&vec![0, 0]][0] else {
        panic!("point expected")
    };
    close(p[0], 0.);
    close(p[1], 2.);
    close(p[2], 3.);
}
