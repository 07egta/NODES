//! Independent analytic dimension fixtures for #1053; no solver or GUI changes.
//! Run with `cargo test --locked --test sketch_1053_dimensions -- --nocapture`.
//! The geometry oracle uses coordinates, Euclidean norms and trigonometry,
//! not the solver's own dimension measurement or residual implementation.

use nodes::sketch_nodes::session::{SketchSession, SolveAttempt};
use solidcraft_geom::Vec2;
use std::io::{self, Write};

const TOL: f64 = 1e-6;

const POLAR: &str = "point axis_tip 12 0
fix axis_tip
line axis origin axis_tip
point p 8 4
line ray origin p
length ray 10
angle axis ray 30";

const TWO_ANCHORS: &str = "point anchor 8 0
fix anchor
point p 4.2 3.1
distance origin p 5
distance anchor p 5";

const CIRCLE: &str = "circle c 2 -3 3
dx origin c.center 3
dy origin c.center 4
radius c 5";

const SIGNED_ANGLE: &str = "point p 4 -3
line ray origin p
length ray 5
line_angle ray -30";

const DISTANCE_ONLY: &str = "point p 3 4
distance origin p 5";

fn near(actual: f64, expected: f64) {
    assert!(
        actual.is_finite() && (actual - expected).abs() <= TOL,
        "actual={actual:.12e}, expected={expected:.12e}"
    );
}

fn point(session: &SketchSession, id: &str) -> Vec2 {
    let sk = session.sketch();
    sk.point(sk.resolve_point(id).unwrap()).unwrap()
}

fn dimension_at(session: &SketchSession, line: usize) -> String {
    let mut matches = session
        .sketch()
        .constraints
        .iter()
        .filter(|c| c.kind.is_dimension() && session.source_line(&c.id) == Some(line));
    let id = matches.next().unwrap().id.clone();
    assert!(
        matches.next().is_none(),
        "ambiguous dimension at line {line}"
    );
    id
}

fn check_solve(session: &SketchSession, attempt: &SolveAttempt, dof: usize, label: &str) {
    assert!(attempt.committed, "{label}: {:?}", attempt.report);
    assert_eq!(attempt.dof(), Some(dof), "{label}: {:?}", attempt.report);
    assert!(attempt.report.folded.is_empty(), "{label}");
    let max = attempt.report.max_residual;
    assert!(max.is_finite() && max <= TOL, "{label}: residual={max}");
    let mut dimension_max = 0.0_f64;
    for c in &session.sketch().constraints {
        if c.kind.is_dimension() {
            let residual = session.diagnostic(&c.id).unwrap().residual.unwrap();
            assert!(
                residual.is_finite() && residual.abs() <= TOL,
                "{label}: {} residual={residual}",
                c.id
            );
            dimension_max = dimension_max.max(residual.abs());
        }
    }
    // Write directly to stdout so successful measurements are visible in the
    // existing cargo test CI logs even when the Rust harness captures println!.
    writeln!(
        io::stdout().lock(),
        "{label}: dof={dof}, max_residual={max:.12e}, dimension_residual={dimension_max:.12e}"
    )
    .unwrap();
}

fn check_point(session: &SketchSession, id: &str, x: f64, y: f64) {
    let p = point(session, id);
    near(p.x, x);
    near(p.y, y);
    writeln!(
        io::stdout().lock(),
        "{id}: actual=({:.12e},{:.12e}), expected=({x:.12e},{y:.12e})",
        p.x,
        p.y
    )
    .unwrap();
}

fn check_ray(session: &SketchSession, length: f64, degrees: f64) {
    let angle = degrees.to_radians();
    check_point(session, "origin", 0.0, 0.0);
    check_point(session, "p", length * angle.cos(), length * angle.sin());
    let p = point(session, "p");
    near(p.x.hypot(p.y), length);
    near(p.y.atan2(p.x), angle);
}

#[test]
fn length_and_relative_angle_batch_edit_round_trip() {
    let mut session = SketchSession::from_text(POLAR).unwrap();
    let length = dimension_at(&session, 6);
    let angle = dimension_at(&session, 7);
    let initial = session.solve();
    check_solve(&session, &initial, 0, "polar initial");
    check_ray(&session, 10.0, 30.0);
    check_point(&session, "axis_tip", 12.0, 0.0);

    for (l, a) in [(14.0, 60.0_f64), (7.0, 25.0), (10.0, 30.0)] {
        let edit = session
            .edit_dimensions(&[(&length, l), (&angle, a.to_radians())])
            .unwrap();
        check_solve(&session, &edit, 0, "polar edit");
        check_ray(&session, l, a);
        check_point(&session, "axis_tip", 12.0, 0.0);
    }

    let fresh = session.solve();
    check_solve(&session, &fresh, 0, "polar re-solve");
    check_ray(&session, 10.0, 30.0);
}

#[test]
fn two_distances_keep_the_positive_intersection_branch() {
    let mut session = SketchSession::from_text(TWO_ANCHORS).unwrap();
    let first = dimension_at(&session, 4);
    let second = dimension_at(&session, 5);
    let initial = session.solve();
    check_solve(&session, &initial, 0, "two distances initial");
    check_point(&session, "p", 4.0, 3.0);

    // Intersections of circles centered at (0,0) and (8,0).
    // The other root has negative y; continuation must retain the initial side.
    for (x, y) in [(6.0_f64, 4.0_f64), (3.0, 4.0), (4.0, 3.0)] {
        let d0 = x.hypot(y);
        let d1 = (x - 8.0).hypot(y);
        let edit = session
            .edit_dimensions(&[(&first, d0), (&second, d1)])
            .unwrap();
        check_solve(&session, &edit, 0, "two distances edit");
        check_point(&session, "origin", 0.0, 0.0);
        check_point(&session, "anchor", 8.0, 0.0);
        check_point(&session, "p", x, y);
        let p = point(&session, "p");
        near(p.x.hypot(p.y), d0);
        near((p.x - 8.0).hypot(p.y), d1);
    }
}

#[test]
fn coordinate_distances_and_radius_batch_edit_preserve_quadrant() {
    let mut session = SketchSession::from_text(CIRCLE).unwrap();
    let dx = dimension_at(&session, 2);
    let dy = dimension_at(&session, 3);
    let radius = dimension_at(&session, 4);
    let initial = session.solve();
    check_solve(&session, &initial, 0, "circle initial");
    check_point(&session, "c.center", 3.0, -4.0);
    let c = session.sketch().curve_index("c").unwrap();
    near(session.sketch().radius(c).unwrap(), 5.0);

    // dx/dy are unsigned magnitudes in the current API, not signed targets.
    for (x, y, r) in [(6.0, 2.0, 8.0), (1.0, 5.0, 2.0), (3.0, 4.0, 5.0)] {
        let edit = session
            .edit_dimensions(&[(&dx, x), (&dy, y), (&radius, r)])
            .unwrap();
        check_solve(&session, &edit, 0, "circle edit");
        check_point(&session, "c.center", x, -y);
        near(session.sketch().radius(c).unwrap(), r);
    }
}

#[test]
fn signed_line_angle_edits_use_radians_not_degrees() {
    let mut session = SketchSession::from_text(SIGNED_ANGLE).unwrap();
    let angle = dimension_at(&session, 4);
    let initial = session.solve();
    check_solve(&session, &initial, 0, "signed angle initial");
    check_ray(&session, 5.0, -30.0);

    for degrees in [-60.0_f64, -15.0, -30.0] {
        let edit = session
            .edit_dimensions(&[(&angle, degrees.to_radians())])
            .unwrap();
        check_solve(&session, &edit, 0, "signed angle edit");
        check_ray(&session, 5.0, degrees);
    }
}

#[test]
fn distance_only_has_one_remaining_degree_of_freedom() {
    let mut session = SketchSession::from_text(DISTANCE_ONLY).unwrap();
    let distance = dimension_at(&session, 2);
    let initial = session.solve();
    check_solve(&session, &initial, 1, "distance only initial");
    near(point(&session, "p").dist(Vec2::ZERO), 5.0);

    // The direction is not uniquely constrained. Assert the locus, not an
    // arbitrary choice of coordinates or a globally unique solution.
    for value in [8.0, 2.0, 5.0] {
        let edit = session.edit_dimensions(&[(&distance, value)]).unwrap();
        check_solve(&session, &edit, 1, "distance only edit");
        let p = point(&session, "p");
        near(p.x.hypot(p.y), value);
        check_point(&session, "origin", 0.0, 0.0);
    }
}
