//! Independent geometric-only solver contracts for #1053 (no dimensions or UI).
//!
//! Expected local DOF = number of free coordinates/radii minus the analytic
//! constraint rank at a nondegenerate solution. The geometric checks below
//! read the returned geometry, not the solver's residual/Jacobian helpers.
//! Distances use sketch units; normalized dot/cross products are dimensionless.
//! A failed solve's DOF is a local rank diagnostic, not a feasible solution.

use solidcraft_geom::Vec2;
use solidcraft_sketch::{ConstraintKind, Sketch, SolveReport, SolveStatus, solve};

const TOL: f64 = 1e-6;
const GEOM_TOL: f64 = 2e-6;

fn point(sk: &mut Sketch, x: f64, y: f64, fixed: bool) -> usize {
    let p = sk.add_point(Vec2::new(x, y), None).unwrap();
    sk.points[p].fixed = fixed;
    p
}

fn line(sk: &mut Sketch, a: usize, b: usize) -> usize {
    sk.add_line_pts(a, b, None).unwrap()
}

fn constrain(sk: &mut Sketch, kind: ConstraintKind) -> String {
    sk.add_constraint(kind, None).unwrap()
}

fn position(sk: &Sketch, p: usize) -> Vec2 {
    sk.point(p).unwrap()
}

fn near(value: f64, expected: f64) {
    assert!(
        value.is_finite() && (value - expected).abs() < GEOM_TOL,
        "{value} != {expected}"
    );
}

fn solved(sk: &mut Sketch, dof: usize) -> SolveReport {
    let report = solve(sk);
    assert_eq!(report.status, SolveStatus::Solved, "{report:?}");
    assert_eq!(report.dof, dof, "{report:?}");
    assert!(
        report.max_residual.is_finite() && report.max_residual < TOL,
        "{report:?}"
    );
    assert!(report.failing.is_empty(), "{report:?}");
    report
}

fn unit_direction(sk: &Sketch, a: usize, b: usize) -> Vec2 {
    let d = position(sk, b) - position(sk, a);
    let length = d.x.hypot(d.y);
    // Reject the trivial collapsed-line solution before normalization.
    assert!(length.is_finite() && length > 1.0);
    Vec2::new(d.x / length, d.y / length)
}

#[test]
fn parallel_and_perpendicular_of_oblique_reference_with_reversed_endpoints() {
    // Fixed 3-4-5 reference; two independent moving endpoints.
    // Four free coordinates, one direction equation each: rank 2, DOF 2.
    for reversed in [false, true] {
        let mut sk = Sketch::new();
        let end = point(&mut sk, 3.0, 4.0, true);
        let p = point(&mut sk, -6.1, -7.8, false);
        let q = point(&mut sk, -8.1, 5.8, false);
        let reference = line(&mut sk, 0, end);
        let a = if reversed {
            line(&mut sk, p, 0)
        } else {
            line(&mut sk, 0, p)
        };
        let b = line(&mut sk, 0, q);
        constrain(&mut sk, ConstraintKind::Parallel { a: reference, b: a });
        constrain(
            &mut sk,
            ConstraintKind::Perpendicular { a: b, b: reference },
        );
        let report = solved(&mut sk, 2);
        let u = unit_direction(&sk, 0, end);
        let v = unit_direction(&sk, 0, p);
        let w = unit_direction(&sk, 0, q);
        near(u.x * v.y - u.y * v.x, 0.0);
        near(u.x * w.x + u.y * w.y, 0.0);
        near(position(&sk, end).x, 3.0);
        near(position(&sk, end).y, 4.0);
        assert!(!report.point_determined[p]);
        assert!(!report.point_determined[q]);
    }
}

#[test]
fn horizontal_and_vertical_line_and_point_forms() {
    // Four free coordinates minus two independent scalar equations = DOF 2.
    for point_form in [false, true] {
        let mut sk = Sketch::new();
        let p = point(&mut sk, -7.0, 0.4, false);
        let q = point(&mut sk, -0.3, 6.0, false);
        let h = line(&mut sk, p, 0);
        let v = line(&mut sk, 0, q);
        let (horizontal, vertical) = if point_form {
            (
                ConstraintKind::HorizontalPoints { p, q: 0 },
                ConstraintKind::VerticalPoints { p: 0, q },
            )
        } else {
            (
                ConstraintKind::Horizontal { l: h },
                ConstraintKind::Vertical { l: v },
            )
        };
        constrain(&mut sk, horizontal);
        constrain(&mut sk, vertical);
        solved(&mut sk, 2);
        near(position(&sk, p).y, 0.0);
        near(position(&sk, q).x, 0.0);
        unit_direction(&sk, 0, p);
        unit_direction(&sk, 0, q);
    }
}

#[test]
fn coincidence_preserves_floating_translation_then_removes_it_at_origin() {
    // Two free points: 4 variables - 2 independent equations = 2.
    let mut sk = Sketch::new();
    let p = point(&mut sk, 2.0, 3.0, false);
    let q = point(&mut sk, 2.2, 2.7, false);
    constrain(&mut sk, ConstraintKind::Coincident { p, q });
    let report = solved(&mut sk, 2);
    near(position(&sk, p).dist(position(&sk, q)), 0.0);
    assert!(!report.point_determined[p]);
    assert!(!report.point_determined[q]);

    // Anchoring either point adds two independent equations: 4 - 4 = 0.
    constrain(&mut sk, ConstraintKind::Coincident { p, q: 0 });
    let report = solved(&mut sk, 0);
    near(position(&sk, p).dist(Vec2::ZERO), 0.0);
    near(position(&sk, q).dist(Vec2::ZERO), 0.0);
    assert!(report.point_determined[p]);
    assert!(report.point_determined[q]);
}

#[test]
fn concentric_circles_keep_independent_radii() {
    // Fixed reference center, movable center and two free radii:
    // 4 variables - 2 center equations = DOF 2, not 0 or 1.
    let mut sk = Sketch::new();
    let a = sk.add_circle(Vec2::ZERO, 5.0, Some(0), None).unwrap();
    let p = point(&mut sk, 0.3, -0.4, false);
    let b = sk.add_circle(position(&sk, p), 2.0, Some(p), None).unwrap();
    constrain(&mut sk, ConstraintKind::Concentric { a, b });
    let report = solved(&mut sk, 2);
    near(position(&sk, p).dist(Vec2::ZERO), 0.0);
    near(sk.radius(a).unwrap(), 5.0);
    near(sk.radius(b).unwrap(), 2.0);
    assert!(report.point_determined[p]);
    assert!(!report.curve_determined[a]);
    assert!(!report.curve_determined[b]);
}

#[test]
fn line_circle_tangency_is_distance_to_supporting_line() {
    // Free center and radius: 3 variables - 1 tangency equation = DOF 2.
    for reverse in [false, true] {
        let mut sk = Sketch::new();
        let end = point(&mut sk, 10.0, 0.0, true);
        let l = if reverse {
            line(&mut sk, end, 0)
        } else {
            line(&mut sk, 0, end)
        };
        let c = sk
            .add_circle(Vec2::new(5.0, -3.2), 3.0, None, None)
            .unwrap();
        constrain(&mut sk, ConstraintKind::Tangent { a: c, b: l });
        solved(&mut sk, 2);
        let center = sk.center(c).unwrap();
        let r = sk.radius(c).unwrap();
        assert!(r.is_finite() && r > 1.0);
        assert!(center.y < 0.0);
        near(center.y.abs() - r, 0.0);
        near(position(&sk, end).x, 10.0);
        near(position(&sk, end).y, 0.0);
    }
}

#[test]
fn circle_circle_tangency_external_and_internal_branches() {
    // Fixed first circle; second has 3 free variables, one equation.
    // For R=5 and seed r=3, the analytic contact distances are 8 and 2.
    for (initial_x, external) in [(8.2, true), (2.2, false)] {
        let mut sk = Sketch::new();
        let a = sk.add_circle(Vec2::ZERO, 5.0, Some(0), None).unwrap();
        sk.curves[a].fixed = true;
        let b = sk
            .add_circle(Vec2::new(initial_x, 0.0), 3.0, None, None)
            .unwrap();
        constrain(&mut sk, ConstraintKind::Tangent { a, b });
        solved(&mut sk, 2);
        let distance = sk.center(a).unwrap().dist(sk.center(b).unwrap());
        let ra = sk.radius(a).unwrap();
        let rb = sk.radius(b).unwrap();
        near(ra, 5.0);
        assert!(rb.is_finite() && rb > 1.0 && rb < ra);
        assert!(distance > 0.5);
        near(distance, if external { ra + rb } else { ra - rb });
    }
}

#[test]
fn duplicate_horizontal_is_redundant_not_a_conflict() {
    // Two scalar rows but rank one: DOF 1, not fully constrained.
    let mut sk = Sketch::new();
    let p = point(&mut sk, 8.0, 0.3, false);
    let l = line(&mut sk, 0, p);
    constrain(&mut sk, ConstraintKind::Horizontal { l });
    let duplicate = constrain(&mut sk, ConstraintKind::Horizontal { l });
    let report = solved(&mut sk, 1);
    assert!(report.redundant.contains(&duplicate), "{report:?}");
    near(position(&sk, p).y, 0.0);
    unit_direction(&sk, 0, p);
}

#[test]
fn fixed_nondegenerate_lines_cannot_be_parallel_and_perpendicular() {
    // Fixed perpendicular unit directions: parallel residual magnitude 1,
    // perpendicular residual zero, no free variables. No collapse is possible.
    let mut sk = Sketch::new();
    let p = point(&mut sk, 5.0, 0.0, true);
    let q = point(&mut sk, 0.0, 5.0, true);
    let a = line(&mut sk, 0, p);
    let b = line(&mut sk, 0, q);
    constrain(&mut sk, ConstraintKind::Perpendicular { a, b });
    let impossible = constrain(&mut sk, ConstraintKind::Parallel { a, b });
    let before = sk.points.clone();
    let report = solve(&mut sk);
    assert_eq!(report.status, SolveStatus::Failed, "{report:?}");
    assert_eq!(report.dof, 0, "{report:?}");
    near(report.max_residual, 1.0);
    assert!(report.failing.contains(&impossible), "{report:?}");
    assert_eq!(sk.points, before);
}

#[test]
fn conflicting_coincidences_cannot_commit_a_compromise() {
    // p must equal (0,0) and (4,0). For any candidate,
    // max(|p.x|, |p.x-4|) >= 2 by the triangle inequality.
    // Four residual rows, rank 2 on the two free coordinates (local DOF 0).
    let mut sk = Sketch::new();
    let anchor = point(&mut sk, 4.0, 0.0, true);
    let p = point(&mut sk, 1.0, 0.2, false);
    let first = constrain(&mut sk, ConstraintKind::Coincident { p, q: 0 });
    let second = constrain(&mut sk, ConstraintKind::Coincident { p, q: anchor });
    let before = sk.points.clone();
    let report = solve(&mut sk);
    assert_eq!(report.status, SolveStatus::Failed, "{report:?}");
    assert_eq!(report.dof, 0, "{report:?}");
    assert!(
        report.max_residual.is_finite() && report.max_residual >= 2.0 - TOL,
        "{report:?}"
    );
    assert!(
        report.failing.contains(&first) || report.failing.contains(&second),
        "{report:?}"
    );
    assert_eq!(sk.points, before);
}

#[test]
fn invalid_geometric_references_are_rejected_without_mutation() {
    let mut sk = Sketch::new();
    let p = point(&mut sk, 4.0, 0.0, false);
    let l = line(&mut sk, 0, p);
    let c = sk.add_circle(Vec2::ZERO, 3.0, Some(0), None).unwrap();
    let before = sk.clone();
    for invalid in [
        ConstraintKind::Parallel { a: l, b: c },
        ConstraintKind::Concentric { a: c, b: l },
        ConstraintKind::Horizontal { l: usize::MAX },
        ConstraintKind::Coincident { p, q: p },
    ] {
        assert!(sk.add_constraint(invalid, None).is_err());
        assert_eq!(sk, before);
    }
}
