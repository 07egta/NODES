use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::data_tree::MatchMode;
use nodes::model::{Curve, DataType, NodeKind as K, Tree, Value};
use nodes::multi_port::OutputPort;
use nodes::standard_outputs::{CurveParameterSpace, solve, solve_evaluate_curve};
use std::f64::consts::FRAC_PI_2;
use std::sync::Arc;

fn curve(geometry: CurveGeometry) -> Tree {
    // Deliberately coarse preview unrelated to the mathematical geometry:
    // the node must not use display points as its evaluation source.
    Tree::single(Value::Curve(Arc::new(Curve {
        points: vec![[100., 0., 0.], [101., 0., 0.]],
        closed: geometry.periodic(),
        geometry: Some(geometry),
    })))
}

fn parameters(values: &[f64]) -> Tree {
    Tree {
        branches: [(vec![0], values.iter().copied().map(Value::Number).collect())].into(),
    }
}

fn evaluate(
    geometry: CurveGeometry,
    values: &[f64],
    space: CurveParameterSpace,
) -> Vec<(OutputPort, Tree)> {
    solve_evaluate_curve(
        &[curve(geometry), parameters(values)],
        MatchMode::Longest,
        space,
        &|| false,
    )
    .unwrap()
}

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-11, "{actual} != {expected}");
}

fn sample(
    result: &[(OutputPort, Tree)],
    index: usize,
    point: [f64; 3],
    tangent: [f64; 3],
    angle: f64,
) {
    for (lane, expected) in [point, tangent].into_iter().enumerate() {
        let Value::Point(actual) = &result[lane].1.branches[&[0][..]][index] else {
            panic!("expected a point/vector tuple");
        };
        for (&actual, expected) in actual.iter().zip(expected) {
            near(actual, expected);
        }
    }
    near(
        result[2].1.branches[&[0][..]][index].number().unwrap(),
        angle,
    );
}

fn parabola() -> CurveGeometry {
    // For s=(t-2)/4, the quadratic Bezier is exactly (s,s^2,0).
    CurveGeometry::nurbs(
        NurbsCurve::new(
            2,
            vec![[0., 0., 0.], [0.5, 0., 0.], [1., 1., 0.]],
            vec![1.; 3],
            vec![2., 2., 2., 6., 6., 6.],
        )
        .unwrap(),
    )
}

#[test]
fn native_domain_and_reparameterized_parabola_have_three_independent_lanes() {
    let geometry = parabola();
    let native = evaluate(
        geometry.clone(),
        &[2., 3., 4., 5., 6.],
        CurveParameterSpace::Native,
    );
    let normalized = evaluate(
        geometry.clone(),
        &[0., 0.25, 0.5, 0.75, 1.],
        CurveParameterSpace::Normalized,
    );
    let reparameterized = evaluate(
        geometry.unit_domain().unwrap(),
        &[0., 0.25, 0.5, 0.75, 1.],
        CurveParameterSpace::Native,
    );
    for output in [&native, &normalized, &reparameterized] {
        assert_eq!(
            output
                .iter()
                .map(|(port, _)| (port.id, port.label, port.kind))
                .collect::<Vec<_>>(),
            vec![
                (4, "Point", DataType::Point),
                (5, "Tangent", DataType::Point),
                (6, "Angle", DataType::Number),
            ]
        );
        for (_, lane) in output {
            assert_eq!(lane.item_count(), 5);
        }
        for (i, s) in [0_f64, 0.25, 0.5, 0.75, 1.].into_iter().enumerate() {
            let length = 1_f64.hypot(2. * s);
            sample(
                output,
                i,
                [s, s * s, 0.],
                [1. / length, 2. * s / length, 0.],
                0.,
            );
        }
    }
    let old = solve(
        K::CurveEvaluate,
        &[curve(geometry), parameters(&[0.5])],
        MatchMode::Longest,
        None,
        &|| false,
    )
    .unwrap();
    let diagonal = 1. / 2_f64.sqrt();
    sample(&old, 0, [0.5, 0.25, 0.], [diagonal, diagonal, 0.], 0.);
}

#[test]
fn reversed_native_trim_keeps_oriented_tangent_and_inward_endpoints() {
    let reversed = parabola().subcurve(0.25, 0.75).unwrap().reversed();
    let result = evaluate(reversed, &[5., 4., 3.], CurveParameterSpace::Native);
    for (i, s) in [0.75_f64, 0.5, 0.25].into_iter().enumerate() {
        let length = 1_f64.hypot(2. * s);
        sample(
            &result,
            i,
            [s, s * s, 0.],
            [-1. / length, -2. * s / length, 0.],
            0.,
        );
    }
}

#[test]
fn exact_native_knot_preserves_corner_and_trim_sides() {
    // Nonuniform, non-binary knot: conversion to and from [0,1] can
    // select the wrong side of this exact native corner.
    let basis = NurbsCurve::new(
        1,
        vec![[0., 0., 0.], [2., 0., 0.], [2., 2., 0.]],
        vec![1.; 3],
        vec![-3., -3., 0.1, 9., 9.],
    )
    .unwrap();
    let forward = CurveGeometry::nurbs(basis.clone());
    let reversed = forward.reversed();
    for (geometry, tangent, angle) in [
        (forward, [0., 1., 0.], FRAC_PI_2),
        (reversed, [-1., 0., 0.], FRAC_PI_2),
        (
            CurveGeometry::nurbs_on_interval(basis.clone(), [-3., 0.1]).unwrap(),
            [1., 0., 0.],
            0.,
        ),
        (
            CurveGeometry::nurbs_on_interval(basis, [0.1, 9.]).unwrap(),
            [0., 1., 0.],
            0.,
        ),
    ] {
        let result = evaluate(geometry, &[0.1], CurveParameterSpace::Native);
        sample(&result, 0, [2., 0., 0.], tangent, angle);
    }
}

#[test]
fn periodic_quadratic_spline_matches_exact_midpoints_and_seam_tangents() {
    // Uniform periodic quadratic B-spline: at each quarter knot the
    // point is the average of the two adjacent controls, and its tangent
    // is along their difference.
    let geometry = CurveGeometry::nurbs(
        NurbsCurve::uniform(
            vec![[0., 0., 0.], [2., 0., 0.], [2., 2., 0.], [0., 2., 0.]],
            2,
            true,
        )
        .unwrap(),
    );
    assert!(geometry.periodic());
    let result = evaluate(
        geometry,
        &[0., 0.25, 0.5, 0.75, 1.],
        CurveParameterSpace::Native,
    );
    for (i, (point, tangent)) in [
        ([1., 0., 0.], [1., 0., 0.]),
        ([2., 1., 0.], [0., 1., 0.]),
        ([1., 2., 0.], [-1., 0., 0.]),
        ([0., 1., 0.], [0., -1., 0.]),
        ([1., 0., 0.], [1., 0., 0.]),
    ]
    .into_iter()
    .enumerate()
    {
        sample(&result, i, point, tangent, 0.);
    }
}

#[test]
fn invalid_parameters_and_stationary_tangents_are_explicit_errors() {
    let geometry = parabola();
    for (space, values) in [
        (
            CurveParameterSpace::Native,
            [1.99, 6.01, f64::NAN, f64::INFINITY],
        ),
        (
            CurveParameterSpace::Normalized,
            [-0.01, 1.01, f64::NAN, f64::NEG_INFINITY],
        ),
    ] {
        for value in values {
            assert!(
                solve_evaluate_curve(
                    &[curve(geometry.clone()), parameters(&[value])],
                    MatchMode::Longest,
                    space,
                    &|| false,
                )
                .is_err()
            );
        }
    }
    // x=(2s-1)^2 has an interior stationary point at s=1/2.
    // The point is valid, but the current grouped contract is atomic:
    // never fabricate a tangent or kink angle for zero velocity.
    let stationary = CurveGeometry::nurbs(
        NurbsCurve::bezier(vec![[1., 0., 0.], [-1., 0., 0.], [1., 0., 0.]]).unwrap(),
    );
    assert!(
        solve_evaluate_curve(
            &[curve(stationary), parameters(&[0.5])],
            MatchMode::Longest,
            CurveParameterSpace::Native,
            &|| false,
        )
        .is_err()
    );
    assert!(
        solve_evaluate_curve(
            &[curve(geometry.clone()), parameters(&[4.])],
            MatchMode::Longest,
            CurveParameterSpace::Native,
            &|| true,
        )
        .is_err()
    );
    assert!(
        solve_evaluate_curve(
            &[parameters(&[4.]), parameters(&[4.])],
            MatchMode::Longest,
            CurveParameterSpace::Native,
            &|| false,
        )
        .is_err()
    );
}

#[test]
fn rational_line_parameter_is_not_arc_length_fraction() {
    // Weights 1:3 give x(s)=12s/(1+2s), not 4s. The derivative
    // dx/ds=12/(1+2s)^2 is strictly positive throughout the interval.
    let geometry = CurveGeometry::nurbs(
        NurbsCurve::new(
            1,
            vec![[0., 0., 0.], [4., 0., 0.]],
            vec![1., 3.],
            vec![-2., -2., 6., 6.],
        )
        .unwrap(),
    );
    let native = evaluate(
        geometry.clone(),
        &[-2., 0., 2., 4., 6.],
        CurveParameterSpace::Native,
    );
    let normalized = evaluate(
        geometry.clone(),
        &[0., 0.25, 0.5, 0.75, 1.],
        CurveParameterSpace::Normalized,
    );
    let reversed = evaluate(
        geometry.reversed(),
        &[6., 4., 2., 0., -2.],
        CurveParameterSpace::Native,
    );
    for (i, x) in [0., 2., 3., 3.6, 4.].into_iter().enumerate() {
        sample(&native, i, [x, 0., 0.], [1., 0., 0.], 0.);
        sample(&normalized, i, [x, 0., 0.], [1., 0., 0.], 0.);
        sample(&reversed, 4 - i, [x, 0., 0.], [-1., 0., 0.], 0.);
    }
}

#[test]
fn constant_curve_and_stationary_endpoint_do_not_fabricate_tangents() {
    let constant = CurveGeometry::nurbs(
        NurbsCurve::bezier(vec![[2., 3., 4.], [2., 3., 4.]]).unwrap(),
    );
    for t in [0., 0.5, 1.] {
        assert!(
            solve_evaluate_curve(
                &[curve(constant.clone()), parameters(&[t])],
                MatchMode::Longest,
                CurveParameterSpace::Native,
                &|| false,
            )
            .is_err()
        );
    }
    // x=s^2: the initial derivative is exactly zero, although the
    // interior and terminal tangents are well defined.
    let stationary = CurveGeometry::nurbs(
        NurbsCurve::bezier(vec![[0., 0., 0.], [0., 0., 0.], [1., 0., 0.]]).unwrap(),
    );
    for (geometry, t) in [(stationary.clone(), 0.), (stationary.reversed(), 0.)] {
        assert!(
            solve_evaluate_curve(
                &[curve(geometry), parameters(&[t])],
                MatchMode::Longest,
                CurveParameterSpace::Native,
                &|| false,
            )
            .is_err()
        );
    }
    let valid = evaluate(stationary, &[0.5, 1.], CurveParameterSpace::Native);
    sample(&valid, 0, [0.25, 0., 0.], [1., 0., 0.], 0.);
    sample(&valid, 1, [1., 0., 0.], [1., 0., 0.], 0.);
}

#[test]
fn rational_quarter_circle_keeps_position_and_tangent_independent_of_preview() {
    let geometry = CurveGeometry::nurbs(
        NurbsCurve::new(
            2,
            vec![[2., 0., 0.], [2., 2., 0.], [0., 2., 0.]],
            vec![1., std::f64::consts::FRAC_1_SQRT_2, 1.],
            vec![10., 10., 10., 14., 14., 14.],
        )
        .unwrap(),
    );
    let q = std::f64::consts::FRAC_1_SQRT_2;
    let output = evaluate(geometry, &[10., 12., 14.], CurveParameterSpace::Native);
    sample(&output, 0, [2., 0., 0.], [0., 1., 0.], 0.);
    sample(&output, 1, [2. * q, 2. * q, 0.], [-q, q, 0.], 0.);
    sample(&output, 2, [0., 2., 0.], [-1., 0., 0.], 0.);
}

#[test]
fn analytic_helix_reversed_trim_matches_native_and_normalized_clocks() {
    let geometry = CurveGeometry::helix(
        [0., 0., 0.],
        [2., 0., 0.],
        [0., 2., 0.],
        [0., 0., 4.],
        1.,
        0.,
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
    let speed = 2. * std::f64::consts::TAU;
    let length = speed.hypot(4.);
    for output in [&native, &normalized] {
        for (i, (point, tangent)) in [
            ([0., -2., 3.], [-speed / length, 0., -4. / length]),
            ([-2., 0., 2.], [0., speed / length, -4. / length]),
            ([0., 2., 1.], [speed / length, 0., -4. / length]),
        ]
        .into_iter()
        .enumerate()
        {
            sample(output, i, point, tangent, 0.);
        }
    }
}
