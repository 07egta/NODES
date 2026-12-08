//! Analytic contract audit for Construct Point, Deconstruct Point and coordinate conversion.
//!
//! These tests exercise the ordinary graph/evaluator path. Expected coordinates
//! are independently specified analytic values, not values copied from the
//! implementation or captured from a Grasshopper runtime.

use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind, Value};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

fn set_params(graph: &mut Graph, node: u64, params: &[(&str, f64)]) {
    let target = graph.node_mut(node).expect("node exists");
    for (key, value) in params {
        target.params.insert((*key).to_owned(), *value);
    }
}

fn add_point(graph: &mut Graph, point: [f64; 3], position: [f32; 2]) -> u64 {
    let node = graph.add(NodeKind::Point, position).unwrap();
    set_params(
        graph,
        node,
        &[("x", point[0]), ("y", point[1]), ("z", point[2])],
    );
    node
}

fn output_values(graph: &Graph, node: u64) -> Vec<Value> {
    let evaluated = Evaluator::default().evaluate(graph, &|| false);
    let result = evaluated
        .outputs
        .get(&node)
        .unwrap_or_else(|| panic!("node {node} was not evaluated"));
    let tree = result
        .as_ref()
        .unwrap_or_else(|error| panic!("node {node} failed: {error}"));
    tree.branches
        .values()
        .flat_map(|branch| branch.iter().cloned())
        .collect()
}

fn point_from_values(values: &[Value]) -> [f64; 3] {
    match values {
        [Value::Point(point)] => *point,
        other => panic!("expected one Point output, got {other:?}"),
    }
}

fn numbers_from_values(values: &[Value]) -> [f64; 3] {
    match values {
        [Value::Number(a), Value::Number(b), Value::Number(c)] => [*a, *b, *c],
        other => panic!("expected three Number outputs, got {other:?}"),
    }
}

fn evaluate_point_node(kind: NodeKind, params: &[(&str, f64)]) -> [f64; 3] {
    let mut graph = Graph::default();
    let node = graph.add(kind, [0.0, 0.0]).unwrap();
    set_params(&mut graph, node, params);
    point_from_values(&output_values(&graph, node))
}

fn evaluate_component(point: [f64; 3], axis: usize) -> f64 {
    let mut graph = Graph::default();
    let source = add_point(&mut graph, point, [0.0, 0.0]);
    let component = graph
        .add(NodeKind::PointComponent, [300.0, 0.0])
        .unwrap();
    set_params(&mut graph, component, &[("axis", axis as f64)]);
    graph.connect(source, component, "point").unwrap();

    match output_values(&graph, component).as_slice() {
        [Value::Number(value)] => *value,
        other => panic!("expected one Number output, got {other:?}"),
    }
}

fn evaluate_point_to_polar(point: [f64; 3]) -> [f64; 3] {
    let mut graph = Graph::default();
    let source = add_point(&mut graph, point, [0.0, 0.0]);
    let converter = graph
        .add(NodeKind::PointToPolar, [300.0, 0.0])
        .unwrap();
    graph.connect(source, converter, "point").unwrap();
    numbers_from_values(&output_values(&graph, converter))
}

fn spherical(angle_degrees: f64, elevation_degrees: f64, radius: f64) -> [f64; 3] {
    evaluate_point_node(
        NodeKind::PointPolar,
        &[
            ("angle", angle_degrees),
            ("elevation", elevation_degrees),
            ("radius", radius),
        ],
    )
}

fn cylindrical(angle_degrees: f64, radius: f64, height: f64) -> [f64; 3] {
    evaluate_point_node(
        NodeKind::PointCylindrical,
        &[
            ("angle", angle_degrees),
            ("radius", radius),
            ("height", height),
        ],
    )
}

fn assert_close(got: f64, want: f64, scale: f64) {
    let tolerance = 64.0 * f64::EPSILON * scale.abs().max(want.abs()).max(1.0);
    assert!(
        (got - want).abs() <= tolerance,
        "got {got:?}, want {want:?}, tolerance {tolerance:?}"
    );
}

fn assert_point_close(got: [f64; 3], want: [f64; 3]) {
    let scale = got
        .iter()
        .chain(want.iter())
        .fold(1.0_f64, |largest, value| largest.max(value.abs()));
    for (actual, expected) in got.into_iter().zip(want) {
        assert_close(actual, expected, scale);
    }
}

#[test]
fn construct_point_maps_xyz_without_reordering_and_preserves_signed_zero() {
    let spec = NodeKind::Point.spec();
    let keys: Vec<_> = spec.inputs.iter().map(|input| input.key).collect();
    assert_eq!(keys, vec!["x", "y", "z"]);
    assert!(spec.description.contains("mm"));

    assert_eq!(
        evaluate_point_node(
            NodeKind::Point,
            &[("x", -12.5), ("y", 0.125), ("z", 42.0)],
        ),
        [-12.5, 0.125, 42.0]
    );

    let signed_zero = evaluate_point_node(
        NodeKind::Point,
        &[("x", -0.0), ("y", 0.0), ("z", -0.0)],
    );
    for (actual, expected) in signed_zero.into_iter().zip([-0.0_f64, 0.0, -0.0]) {
        assert_eq!(actual.to_bits(), expected.to_bits());
    }
}

#[test]
fn deconstruct_point_legacy_selector_extracts_x_y_z_in_order() {
    let point = [-17.5, 0.25, 999.0];
    for (axis, expected) in point.into_iter().enumerate() {
        assert_eq!(evaluate_component(point, axis), expected);
    }
}

#[test]
fn spherical_constructor_uses_degree_azimuth_and_elevation() {
    // The current default is degrees. Azimuth is measured from +X toward +Y;
    // elevation is measured from the XY plane toward +Z.
    assert!(NodeKind::PointPolar.spec().inputs[0].label.contains("度"));

    let cases = [
        (0.0, 0.0, 2.0, [2.0, 0.0, 0.0]),
        (90.0, 0.0, 2.0, [0.0, 2.0, 0.0]),
        (180.0, 0.0, 2.0, [-2.0, 0.0, 0.0]),
        (270.0, 0.0, 2.0, [0.0, -2.0, 0.0]),
        (37.0, 90.0, 2.0, [0.0, 0.0, 2.0]),
        (211.0, -90.0, 2.0, [0.0, 0.0, -2.0]),
        (123.0, 45.0, 0.0, [0.0, 0.0, 0.0]),
    ];

    for (angle, elevation, radius, expected) in cases {
        assert_point_close(spherical(angle, elevation, radius), expected);
    }
}

#[test]
fn cylindrical_constructor_uses_xy_radius_and_world_z() {
    assert!(NodeKind::PointCylindrical.spec().inputs[0]
        .label
        .contains("度"));

    let cases = [
        (0.0, 2.0, 5.0, [2.0, 0.0, 5.0]),
        (90.0, 3.0, -4.0, [0.0, 3.0, -4.0]),
        (180.0, 3.0, 5.0, [-3.0, 0.0, 5.0]),
        (270.0, 4.0, 0.0, [0.0, -4.0, 0.0]),
        (45.0, 0.0, 7.0, [0.0, 0.0, 7.0]),
        (450.0, 2.0, 1.0, [0.0, 2.0, 1.0]),
    ];

    for (angle, radius, height, expected) in cases {
        assert_point_close(cylindrical(angle, radius, height), expected);
    }
}

#[test]
fn point_to_polar_returns_radians_and_canonical_axis_conventions() {
    let elevation_45 = 0.615_479_708_670_387_3;
    let cases = [
        ([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
        ([2.0, 0.0, 0.0], [0.0, 0.0, 2.0]),
        ([0.0, 2.0, 0.0], [FRAC_PI_2, 0.0, 2.0]),
        ([-2.0, 0.0, 0.0], [PI, 0.0, 2.0]),
        ([0.0, -2.0, 0.0], [3.0 * FRAC_PI_2, 0.0, 2.0]),
        ([0.0, 0.0, 3.0], [0.0, FRAC_PI_2, 3.0]),
        ([0.0, 0.0, -4.0], [0.0, -FRAC_PI_2, 4.0]),
        ([1.0, 1.0, 1.0], [PI / 4.0, elevation_45, 3.0_f64.sqrt()]),
        (
            [-2.0, -2.0, 2.0],
            [5.0 * FRAC_PI_2 / 2.0, elevation_45, 12.0_f64.sqrt()],
        ),
    ];

    for (point, expected) in cases {
        let actual = evaluate_point_to_polar(point);
        assert_close(actual[0], expected[0], 1.0);
        assert_close(actual[1], expected[1], 1.0);
        assert_close(actual[2], expected[2], 1.0);
        assert!(
            actual[0] >= 0.0 && actual[0] < TAU,
            "azimuth outside [0, 2π): {:?}",
            actual[0]
        );
    }

    // At the branch cut, both signed-zero sides of the negative X axis map to π.
    let branch_cut = evaluate_point_to_polar([-2.0, -0.0, 0.0]);
    assert_close(branch_cut[0], PI, 1.0);

    // Azimuth is defined as zero at the origin and on either Z pole.
    assert_eq!(evaluate_point_to_polar([0.0, 0.0, 0.0])[0], 0.0);
    assert_eq!(evaluate_point_to_polar([0.0, 0.0, 5.0])[0], 0.0);
    assert_eq!(evaluate_point_to_polar([0.0, 0.0, -5.0])[0], 0.0);
}

#[test]
fn spherical_and_cylindrical_points_round_trip_through_spherical_coordinates() {
    let points = [
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [0.0, -3.0, 0.0],
        [-4.0, 0.0, 0.0],
        [0.0, 0.0, 5.0],
        [0.0, 0.0, -6.0],
        [1.0, 2.0, 3.0],
        [-4.0, -5.0, 6.0],
        [0.0, -0.0, 2.0],
    ];

    for point in points {
        let [azimuth, elevation, radius] = evaluate_point_to_polar(point);
        let rebuilt = spherical(azimuth.to_degrees(), elevation.to_degrees(), radius);
        assert_point_close(rebuilt, point);
    }

    let cylindrical_inputs = [
        (0.0, 2.0, 5.0),
        (90.0, 3.0, -4.0),
        (180.0, 1.0, 0.0),
        (270.0, 4.0, 2.0),
        (35.0, 0.0, 7.0),
    ];
    for (angle, radius, height) in cylindrical_inputs {
        let point = cylindrical(angle, radius, height);
        let [azimuth, elevation, spherical_radius] = evaluate_point_to_polar(point);
        let rebuilt = spherical(
            azimuth.to_degrees(),
            elevation.to_degrees(),
            spherical_radius,
        );
        assert_point_close(rebuilt, point);
    }
}
