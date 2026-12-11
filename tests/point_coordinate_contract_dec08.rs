use nodes::engine::Evaluator;
use nodes::gh_extra;
use nodes::gh_gaps;
use nodes::gh_nodes;
use nodes::model::{DataType, Graph, NodeKind as K, Value};
use nodes::multi_port::{
    PRIMARY_PORT, PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT, Z_PORT, declared_outputs,
};
use nodes::persistence::Project;
use std::f64::consts::{FRAC_PI_2, PI};

type ItemFn = fn(K, &[&Value], &dyn Fn() -> bool) -> Result<Vec<Value>, String>;

fn call_item(run: ItemFn, kind: K, args: &[Value]) -> Result<Vec<Value>, String> {
    let refs: Vec<_> = args.iter().collect();
    run(kind, &refs, &|| false)
}

fn point_from(values: Vec<Value>) -> [f64; 3] {
    match values.as_slice() {
        [Value::Point(point)] => *point,
        other => panic!("expected one point, got {other:?}"),
    }
}

fn numbers_from(values: Vec<Value>) -> Vec<f64> {
    values
        .into_iter()
        .map(|value| match value {
            Value::Number(number) => number,
            other => panic!("expected a number, got {other:?}"),
        })
        .collect()
}

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "actual={actual:?}, expected={expected:?}, tolerance={tolerance:?}"
    );
}

fn close_point(actual: [f64; 3], expected: [f64; 3]) {
    for (actual, expected) in actual.into_iter().zip(expected) {
        close(actual, expected, 1e-10);
    }
}

fn polar_point(angle_degrees: f64, elevation_degrees: f64, radius: f64) -> [f64; 3] {
    point_from(
        call_item(
            gh_gaps::run_item,
            K::PointPolar,
            &[
                Value::Number(angle_degrees),
                Value::Number(elevation_degrees),
                Value::Number(radius),
            ],
        )
        .unwrap(),
    )
}

fn cylindrical_point(angle_degrees: f64, radius: f64, height: f64) -> [f64; 3] {
    point_from(
        call_item(
            gh_gaps::run_item,
            K::PointCylindrical,
            &[
                Value::Number(angle_degrees),
                Value::Number(radius),
                Value::Number(height),
            ],
        )
        .unwrap(),
    )
}

fn to_polar(point: [f64; 3]) -> [f64; 3] {
    let values = call_item(gh_extra::run_item, K::PointToPolar, &[Value::Point(point)]).unwrap();
    let numbers = numbers_from(values);
    [numbers[0], numbers[1], numbers[2]]
}

#[test]
fn point_polar_and_cylindrical_use_world_xy_axis_conventions() {
    for (angle, elevation, radius, expected) in [
        (0., 0., 2., [2., 0., 0.]),
        (90., 0., 2., [0., 2., 0.]),
        (180., 0., 2., [-2., 0., 0.]),
        (270., 0., 2., [0., -2., 0.]),
        (0., 90., 2., [0., 0., 2.]),
        (0., -90., 2., [0., 0., -2.]),
        (123., 45., 0., [0., 0., 0.]),
    ] {
        close_point(polar_point(angle, elevation, radius), expected);
    }

    for (angle, radius, height, expected) in [
        (0., 2., 3., [2., 0., 3.]),
        (90., 2., -3., [0., 2., -3.]),
        (180., 2., 3., [-2., 0., 3.]),
        (270., 2., 3., [0., -2., 3.]),
        (45., 0., -4., [0., 0., -4.]),
    ] {
        close_point(cylindrical_point(angle, radius, height), expected);
    }
}

#[test]
fn point_to_polar_canonicalizes_origin_axes_and_round_trips() {
    for (point, expected) in [
        ([0., 0., 0.], [0., 0., 0.]),
        ([1., 0., 0.], [0., 0., 1.]),
        ([0., 1., 0.], [FRAC_PI_2, 0., 1.]),
        ([-1., 0., 0.], [PI, 0., 1.]),
        ([0., -1., 0.], [3. * FRAC_PI_2, 0., 1.]),
        ([0., 0., 2.], [0., FRAC_PI_2, 2.]),
        ([0., 0., -2.], [0., -FRAC_PI_2, 2.]),
    ] {
        for (actual, expected) in to_polar(point).into_iter().zip(expected) {
            close(actual, expected, 1e-12);
        }
    }

    let signed_zero = to_polar([1., -0.0, -0.0]);
    assert_eq!(signed_zero[0].to_bits(), 0.0_f64.to_bits());
    assert_eq!(signed_zero[1].to_bits(), 0.0_f64.to_bits());

    let original = [2.5, -3.25, 6.75];
    let [azimuth, elevation, radius] = to_polar(original);
    let reconstructed = polar_point(azimuth.to_degrees(), elevation.to_degrees(), radius);
    close_point(reconstructed, original);

    assert!(
        call_item(
            gh_extra::run_item,
            K::PointToPolar,
            &[Value::Point([1.2e308, 1.2e308, 1.2e308])],
        )
        .is_err(),
        "a finite point whose Euclidean radius overflows must not emit infinity"
    );
}

#[test]
fn coordinate_list_masks_are_exact_and_point_data_must_be_finite() {
    let points = [
        Value::Point([-0.0, 2.5, -3.25]),
        Value::Point([4.0, 5.0, 6.0]),
    ];
    let mask = [Value::Number(321.)];
    let flat = gh_extra::run_list(K::PointsToNumbers, &[&points, &mask], &|| false).unwrap();
    let rebuilt = gh_extra::run_list(K::NumbersToPoints, &[&flat, &mask], &|| false).unwrap();
    assert_eq!(rebuilt.len(), points.len());
    for (actual, expected) in rebuilt.iter().zip(points.iter()) {
        let (Value::Point(actual), Value::Point(expected)) = (actual, expected) else {
            panic!("expected point values");
        };
        for (actual, expected) in actual.iter().zip(expected) {
            assert_eq!(actual.to_bits(), expected.to_bits());
        }
    }

    let mask = [Value::Number(31.)];
    let coordinates = [Value::Number(5.), Value::Number(7.)];
    let result = gh_extra::run_list(K::NumbersToPoints, &[&coordinates, &mask], &|| false).unwrap();
    assert_eq!(result, vec![Value::Point([7., 0., 5.])]);

    for invalid_mask in [1.5, 123.5, f64::NAN, f64::INFINITY, 0., -1., 112.] {
        let mask = [Value::Number(invalid_mask)];
        assert!(
            gh_extra::run_list(K::NumbersToPoints, &[&coordinates, &mask], &|| false).is_err(),
            "invalid coordinate mask {invalid_mask:?} was accepted"
        );
    }

    let invalid_point = [Value::Point([1., f64::NAN, 3.])];
    let x_mask = [Value::Number(1.)];
    assert!(
        gh_extra::run_list(K::PointsToNumbers, &[&invalid_point, &x_mask], &|| false).is_err(),
        "unselected non-finite point coordinates must not be silently ignored"
    );
}

#[test]
fn deconstruct_point_component_rejects_invalid_axes_and_coordinates() {
    let point = Value::Point([1.25, -2.5, 3.75]);
    for (axis, expected) in [(0., 1.25), (1., -2.5), (2., 3.75)] {
        let axis = Value::Number(axis);
        let result = call_item(
            gh_nodes::run_item,
            K::PointComponent,
            &[point.clone(), axis],
        )
        .unwrap();
        assert_eq!(numbers_from(result), vec![expected]);
    }

    for invalid_axis in [-1., 0.5, 3., f64::NAN, f64::INFINITY] {
        let axis = Value::Number(invalid_axis);
        assert!(
            call_item(
                gh_nodes::run_item,
                K::PointComponent,
                &[point.clone(), axis]
            )
            .is_err(),
            "invalid axis {invalid_axis:?} was accepted"
        );
    }

    let invalid_point = Value::Point([1., f64::NAN, 3.]);
    let x_axis = Value::Number(0.);
    assert!(
        call_item(
            gh_nodes::run_item,
            K::PointComponent,
            &[invalid_point, x_axis]
        )
        .is_err(),
        "a valid selected coordinate must not hide an invalid coordinate elsewhere"
    );
}

#[test]
fn construct_point_xyz_ports_preserve_axis_order_and_values() {
    let mut graph = Graph::default();
    let point = graph.add(K::Point, [0., 0.]).unwrap();
    {
        let node = graph.node_mut(point).unwrap();
        node.params.insert("x".into(), 12.5);
        node.params.insert("y".into(), -8.25);
        node.params.insert("z".into(), 4.75);
    }

    let declared = declared_outputs(K::Point);
    assert_eq!(
        declared
            .iter()
            .map(|port| (port.id, port.label, port.kind))
            .collect::<Vec<_>>(),
        vec![
            (PRIMARY_PORT, "Result", DataType::Point),
            (X_PORT, "X", DataType::Number),
            (Y_PORT, "Y", DataType::Number),
            (Z_PORT, "Z", DataType::Number),
        ]
    );

    let project = PortProject::from_legacy(Project::new("Point XYZ contract", graph)).unwrap();
    let requested = [
        PortRef {
            node: point,
            port: X_PORT,
        },
        PortRef {
            node: point,
            port: Y_PORT,
        },
        PortRef {
            node: point,
            port: Z_PORT,
        },
    ];
    let mut evaluator = PortEvaluator::default();
    let result = evaluator
        .evaluate_safe(&project, &requested, &|| false)
        .unwrap();
    assert!(!result.cancelled);

    for (port, expected) in requested.into_iter().zip([12.5, -8.25, 4.75]) {
        let tree = result.outputs[&port].as_ref().unwrap();
        let values: Vec<_> = tree.branches.values().flatten().collect();
        assert_eq!(values.len(), 1);
        close(values[0].number().unwrap(), expected, 0.);
    }

    let ordinary = Evaluator::default().evaluate(&project.project.graph, &|| false);
    let tree = ordinary.outputs[&point].as_ref().unwrap();
    assert_eq!(
        tree.branches.values().flatten().next(),
        Some(&Value::Point([12.5, -8.25, 4.75]))
    );
}
