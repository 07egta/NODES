use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::data_tree::MatchMode;
use nodes::model::{Curve, Tree, Value};
use nodes::multi_port::OutputPort;
use nodes::standard_outputs::{CurveParameterSpace, solve_evaluate_curve};
use std::f64::consts::TAU;
use std::sync::Arc;

fn evaluate(
    geometry: CurveGeometry,
    values: &[f64],
    space: CurveParameterSpace,
) -> Vec<(OutputPort, Tree)> {
    let curve = Tree::single(Value::Curve(Arc::new(Curve {
        points: vec![[100., 0., 0.], [101., 0., 0.]],
        closed: false,
        geometry: Some(geometry),
    })));
    let parameters = Tree {
        branches: [(vec![0], values.iter().copied().map(Value::Number).collect())].into(),
    };
    let result =
        solve_evaluate_curve(&[curve, parameters], MatchMode::Longest, space, &|| false).unwrap();
    assert_eq!(result.len(), 3);
    for ((port, lane), id) in result.iter().zip([4, 5, 6]) {
        assert_eq!(port.id, id);
        assert_eq!(lane.item_count(), values.len());
    }
    result
}

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-11, "{actual} != {expected}");
}

fn point(result: &[(OutputPort, Tree)], lane: usize, i: usize) -> [f64; 3] {
    let Value::Point(p) = &result[lane].1.branches[&[0][..]][i] else {
        panic!("expected point/vector tuple");
    };
    *p
}

fn sample(result: &[(OutputPort, Tree)], i: usize, expected_point: [f64; 3], tangent: [f64; 3]) {
    for (lane, expected) in [expected_point, tangent].into_iter().enumerate() {
        for (actual, expected) in point(result, lane, i).into_iter().zip(expected) {
            near(actual, expected);
        }
    }
    near(result[2].1.branches[&[0][..]][i].number().unwrap(), 0.);
}

#[test]
fn finite_extreme_derivatives_still_produce_unit_tangents() {
    // A finite diagonal derivative can have an unrepresentable norm.
    // A tiny diagonal derivative can have a badly rounded subnormal norm.
    // The direction is well-defined in both cases.
    let diagonal = 1. / 2_f64.sqrt();
    for magnitude in [1.3e308, f64::from_bits(2048)] {
        let end = [magnitude, magnitude, 0.];
        let geometry = CurveGeometry::nurbs(NurbsCurve::bezier(vec![[0.; 3], end]).unwrap());
        for space in [CurveParameterSpace::Native, CurveParameterSpace::Normalized] {
            let result = evaluate(geometry.clone(), &[0.5], space);
            let p = point(&result, 0, 0);
            near(p[0] / magnitude, 0.5);
            near(p[1] / magnitude, 0.5);
            near(p[2], 0.);
            let t = point(&result, 1, 0);
            near(t[0], diagonal);
            near(t[1], diagonal);
            near(t[2], 0.);
            near(t[0].hypot(t[1]), 1.);
            near(result[2].1.branches[&[0][..]][0].number().unwrap(), 0.);
        }
    }
}

#[test]
fn tapered_elliptic_helix_has_radial_derivative_in_both_clocks() {
    // H(u)=(2(1+u) cos(2 pi u), (1+u) sin(2 pi u), 3u).
    // Unlike a cylindrical helix, its derivative includes radial growth.
    let geometry = CurveGeometry::helix(
        [0.; 3],
        [2., 0., 0.],
        [0., 1., 0.],
        [0., 0., 3.],
        1.,
        1.,
    )
    .unwrap()
    .subcurve(0.25, 0.75)
    .unwrap()
    .reversed();
    let native = evaluate(
        geometry.clone(),
        &[0.75, 0.5, 0.25],
        CurveParameterSpace::Native,
    );
    let normalized = evaluate(geometry, &[0., 0.5, 1.], CurveParameterSpace::Normalized);
    let expectations = [
        ([0., -1.75, 2.25], [-3.5 * TAU, 1., -3.]),
        ([-3., 0., 1.5], [2., 1.5 * TAU, -3.]),
        ([0., 1.25, 0.75], [2.5 * TAU, -1., -3.]),
    ];
    for output in [&native, &normalized] {
        for (i, (p, d)) in expectations.into_iter().enumerate() {
            let speed = d[0].hypot(d[1]).hypot(d[2]);
            sample(output, i, p, d.map(|x| x / speed));
        }
    }
}
