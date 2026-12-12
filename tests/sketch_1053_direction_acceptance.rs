//! Independent final-acceptance regressions for #1053. No Jacobian or session changes.
//! The oracles use elementary direction geometry, not solver residual helpers.

use solidcraft_geom::Vec2;
use solidcraft_sketch::{Analysis, ConstraintKind, Hold, Sketch, SolveStatus, solve, solve_with};

fn point(sk: &mut Sketch, x: f64, y: f64, fixed: bool) -> usize {
    let p = sk.add_point(Vec2::new(x, y), None).unwrap();
    sk.points[p].fixed = fixed;
    p
}

fn line(sk: &mut Sketch, x: f64, y: f64, fixed: bool) -> (usize, usize) {
    let p = point(sk, x, y, fixed);
    (sk.add_line_pts(0, p, None).unwrap(), p)
}

fn rejected(sk: &mut Sketch, id: &str, analysis: Analysis) {
    let before = sk.points.clone();
    let curves = sk.curves.clone();
    let report = solve_with(sk, &Hold::default(), None, analysis, None);
    assert_eq!(report.status, SolveStatus::Failed, "{report:?}");
    assert!(report.max_residual.is_finite(), "{report:?}");
    assert!(report.max_residual >= 1e-6, "{report:?}");
    assert!(report.failing.iter().any(|s| s == id), "{report:?}");
    assert_eq!(sk.points, before);
    assert_eq!(sk.curves, curves);
    println!(
        "rejected {id}: residual={}, dof={}",
        report.max_residual, report.dof
    );
}

#[test]
fn fixed_zero_length_has_no_direction_in_any_analysis_mode() {
    for analysis in [Analysis::Full, Analysis::Freedom, Analysis::StatusOnly] {
        for variant in 0..4 {
            let mut sk = Sketch::new();
            let (zero, _) = line(&mut sk, 0.0, 0.0, true);
            let (axis, _) = line(&mut sk, 4.0, 0.0, true);
            let kind = match variant {
                0 => ConstraintKind::Parallel { a: zero, b: axis },
                1 => ConstraintKind::Perpendicular { a: zero, b: axis },
                2 => ConstraintKind::Angle {
                    a: zero,
                    b: axis,
                    value: 0.0,
                    flip: false,
                },
                _ => ConstraintKind::LineAngle {
                    l: zero,
                    value: 0.0,
                },
            };
            let id = sk.add_constraint(kind, None).unwrap();
            rejected(&mut sk, &id, analysis);
        }
    }
}

#[test]
fn very_short_but_nondegenerate_directions_keep_their_actual_angle() {
    // With both lengths 1e-8, the old product floor of 1e-12 makes a right
    // angle look like 1e-4 in the sine row; at 1e-10 it looks like 1e-8.
    // The analytic cross/dot of the unit directions is exactly 0 or 1.
    for size in [1e-8, 1e-10] {
        for parallel in [true, false] {
            for satisfied in [true, false] {
                let mut sk = Sketch::new();
                let (a, _) = line(&mut sk, size, 0.0, true);
                let same_axis = parallel == satisfied;
                let (x, y) = if same_axis { (size, 0.0) } else { (0.0, size) };
                let (b, _) = line(&mut sk, x, y, true);
                let kind = if parallel {
                    ConstraintKind::Parallel { a, b }
                } else {
                    ConstraintKind::Perpendicular { a, b }
                };
                let id = sk.add_constraint(kind, None).unwrap();
                if satisfied {
                    let report = solve(&mut sk);
                    assert_eq!(report.status, SolveStatus::Solved, "{report:?}");
                    assert_eq!(report.dof, 0);
                    assert!(report.max_residual < 1e-6);
                } else {
                    rejected(&mut sk, &id, Analysis::Full);
                }
            }
        }
    }
}

#[test]
fn short_relative_angle_is_not_hidden_by_length_scaling() {
    let mut sk = Sketch::new();
    let (a, _) = line(&mut sk, 1e-8, 0.0, true);
    let (b, _) = line(&mut sk, 2e-8, 0.0, true);
    let id = sk
        .add_constraint(
            ConstraintKind::Angle {
                a,
                b,
                value: 0.25,
                flip: false,
            },
            None,
        )
        .unwrap();
    // Actual angle 0, target 0.25 rad; scaled legacy residual 2.5e-7.
    rejected(&mut sk, &id, Analysis::Full);
}

#[test]
fn forcing_a_free_endpoint_to_the_origin_cannot_satisfy_perpendicular() {
    let mut sk = Sketch::new();
    let (a, _) = line(&mut sk, 4.0, 0.0, true);
    let (b, end) = line(&mut sk, 0.0, 5.0, false);
    let id = sk
        .add_constraint(ConstraintKind::Perpendicular { a, b }, None)
        .unwrap();
    sk.add_constraint(ConstraintKind::Coincident { p: end, q: 0 }, None)
        .unwrap();
    // Coincidence fixes both coordinates at the origin, so b has no direction.
    rejected(&mut sk, &id, Analysis::Full);
}

#[test]
fn fixed_shared_endpoint_arc_requires_a_real_tangent_line() {
    for length in [0.0, 4.0] {
        let mut sk = Sketch::new();
        let (a, _) = line(&mut sk, length, 0.0, true);
        let b = sk
            .add_arc(
                Vec2::new(0.0, 2.0),
                Vec2::ZERO,
                Vec2::new(2.0, 2.0),
                [None, Some(0), None],
                None,
            )
            .unwrap();
        sk.curves[b].fixed = true;
        let id = sk
            .add_constraint(ConstraintKind::Tangent { a, b }, None)
            .unwrap();
        if length == 0.0 {
            rejected(&mut sk, &id, Analysis::Full);
        } else {
            // A horizontal line through the bottom of the radius-2 circle is tangent.
            let report = solve(&mut sk);
            assert_eq!(report.status, SolveStatus::Solved, "{report:?}");
            assert_eq!(report.dof, 0);
            assert!(report.max_residual < 1e-6);
        }
    }
}

#[test]
fn coincident_full_circles_are_not_an_isolated_tangency() {
    for (x, valid) in [(0.0, false), (4.0, true)] {
        let mut sk = Sketch::new();
        let a = sk.add_circle(Vec2::ZERO, 2.0, None, None).unwrap();
        let b = sk.add_circle(Vec2::new(x, 0.0), 2.0, None, None).unwrap();
        sk.curves[a].fixed = true;
        sk.curves[b].fixed = true;
        let id = sk
            .add_constraint(ConstraintKind::Tangent { a, b }, None)
            .unwrap();
        if valid {
            // Center distance equals the sum of radii.
            let report = solve(&mut sk);
            assert_eq!(report.status, SolveStatus::Solved, "{report:?}");
            assert_eq!(report.dof, 0);
            assert!(report.max_residual < 1e-6);
        } else {
            rejected(&mut sk, &id, Analysis::Full);
        }
    }
}
