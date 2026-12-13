use nodes::cam::{CamError, Fixture, Island, Job, MoveKind, Obstacle, Operation, Units};
use solidcraft_geom::{Aabb2, Vec2};

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Aabb2 {
    Aabb2 {
        min: Vec2::new(x0, y0),
        max: Vec2::new(x1, y1),
    }
}

fn job(operation: Operation) -> Job {
    Job {
        units: Units::Millimetres,
        operation,
        stock: rect(0.0, 0.0, 20.0, 20.0),
        target: rect(4.0, 4.0, 16.0, 16.0),
        stock_thickness: 5.0,
        tool_radius: 1.0,
        depth: 2.5,
        stepdown: 1.0,
        stepover: 1.0,
        clearance_z: 3.0,
        islands: vec![],
        fixtures: vec![],
        grid: [160, 160],
    }
}

#[test]
fn rectangle_depth_and_continuous_retracted_moves() {
    let preview = job(Operation::Pocket).preview(&|| false).unwrap();
    assert!(preview.machine_unverified);
    let mut depths: Vec<_> = preview
        .moves
        .iter()
        .filter(|m| m.kind == MoveKind::Cut)
        .map(|m| m.to.z)
        .collect();
    depths.sort_by(f64::total_cmp);
    depths.dedup();
    assert_eq!(depths, [-2.5, -2.0, -1.0]);
    for m in &preview.moves {
        match m.kind {
            MoveKind::Traverse => {
                assert_eq!(m.from.z, 3.0);
                assert_eq!(m.to.z, 3.0);
            }
            MoveKind::Cut => {
                assert_eq!(m.from.y, m.to.y);
                assert_eq!(m.from.z, m.to.z);
                for p in [m.from, m.to] {
                    assert!((5.0..=15.0).contains(&p.x));
                    assert!((5.0..=15.0).contains(&p.y));
                }
            }
            MoveKind::Plunge | MoveKind::Retract => {
                assert_eq!(m.from.x, m.to.x);
                assert_eq!(m.from.y, m.to.y);
            }
        }
    }
    for pair in preview.moves.windows(2) {
        assert_eq!(pair[0].to, pair[1].from);
    }
    assert_eq!(preview.moves.last().unwrap().to.z, 3.0);
}

#[test]
fn inner_and_outer_offsets_have_analytic_bounds() {
    for (op, lo, hi) in [
        (Operation::InnerContour, 5.000001, 14.999999),
        (Operation::OuterContour, 2.999999, 17.000001),
    ] {
        let preview = job(op).preview(&|| false).unwrap();
        let first: Vec<_> = preview
            .moves
            .iter()
            .filter(|m| m.kind == MoveKind::Cut && m.to.z == -1.0)
            .collect();
        assert_eq!(first.len(), 4);
        let length: f64 = first.iter().map(|m| m.from.dist(m.to)).sum();
        assert!((length - 4.0 * (hi - lo)).abs() < 1e-9);
        assert!((first[0].from.x - lo).abs() < 1e-9);
        assert!((first[0].from.y - lo).abs() < 1e-9);
        assert_eq!(first[0].from, first[3].to);
    }
}

#[test]
fn holes_split_passes_without_crossing_protected_material() {
    let mut j = job(Operation::Pocket);
    j.islands.push(Island::Rectangle(rect(7.0, 8.0, 9.0, 12.0)));
    let circle = Vec2::new(12.0, 10.0);
    j.islands.push(Island::Circle {
        center: circle,
        radius: 1.2,
    });
    let p = j.preview(&|| false).unwrap();
    assert!(p.moves.iter().any(|m| m.kind == MoveKind::Traverse));
    for m in p.moves.iter().filter(|m| m.kind == MoveKind::Cut) {
        let lo = m.from.x.min(m.to.x);
        let hi = m.from.x.max(m.to.x);
        let y = m.from.y;
        // Independent point-to-segment distance for horizontal scan lines.
        let circle_dist = (circle.x - circle.x.clamp(lo, hi)).hypot(circle.y - y);
        assert!(circle_dist >= 2.2);
        // Rectangular obstacle expanded by the cutter's radius.
        assert!(!(7.0..=13.0).contains(&y) || hi < 6.0 || lo > 10.0);
    }
    // Protected islands necessarily reduce the removed material.
    let plain = job(Operation::Pocket).preview(&|| false).unwrap();
    assert!(p.stock.remaining_min_mm3 > plain.stock.remaining_min_mm3);
}

#[test]
fn one_layer_contour_stock_interval_contains_analytic_sweep() {
    let mut j = job(Operation::InnerContour);
    j.depth = 1.0;
    j.stepdown = 1.0;
    let p = j.preview(&|| false).unwrap();
    let side = 10.0 - 2e-6;
    let r = 1.0;
    // Minkowski sum of square and disk, minus its inset square.
    let area =
        side * side + 4.0 * side * r + std::f64::consts::PI * r * r - (side - 2.0 * r).powi(2);
    let expected = 2000.0 - area;
    assert!(p.stock.remaining_min_mm3 <= expected);
    assert!(expected <= p.stock.remaining_max_mm3);
    assert!(p.stock.remaining_max_mm3 - p.stock.remaining_min_mm3 < 40.0);
}

#[test]
fn fixture_and_clearance_fail_closed() {
    let mut j = job(Operation::Pocket);
    j.fixtures.push(Fixture {
        footprint: rect(8.0, 8.0, 9.0, 9.0),
        top_z: 1.0,
    });
    assert!(matches!(
        j.preview(&|| false),
        Err(CamError::Collision {
            obstacle: Obstacle::Fixture(0),
            ..
        })
    ));
    j.fixtures[0].top_z = 3.0;
    assert_eq!(
        j.preview(&|| false),
        Err(CamError::InsufficientClearance(0))
    );
}

#[test]
fn invalid_geometry_units_budget_and_cancel_are_rejected() {
    let mut j = job(Operation::Pocket);
    j.units = Units::Inches;
    assert_eq!(j.preview(&|| false), Err(CamError::UnsupportedUnits));
    j.units = Units::Millimetres;
    j.target = rect(4.0, 4.0, 5.9, 8.0);
    assert_eq!(j.preview(&|| false), Err(CamError::ToolDoesNotFit));
    j.target = rect(-1.0, 4.0, 5.9, 8.0);
    assert_eq!(j.preview(&|| false), Err(CamError::OutsideStock));
    j.target = rect(0.0, 0.0, 20.0, 20.0);
    j.operation = Operation::OuterContour;
    assert_eq!(j.preview(&|| false), Err(CamError::OutsideStock));
    j = job(Operation::Pocket);
    j.depth = 6.0;
    assert_eq!(j.preview(&|| false), Err(CamError::InvalidInput));
    j.depth = f64::NAN;
    assert_eq!(j.preview(&|| false), Err(CamError::InvalidInput));
    j = job(Operation::Pocket);
    j.grid = [usize::MAX, 2];
    assert_eq!(j.preview(&|| false), Err(CamError::WorkLimit));
    assert_eq!(j.preview(&|| true), Err(CamError::Cancelled));
}

#[test]
fn completely_blocked_pocket_has_no_path() {
    let mut j = job(Operation::Pocket);
    j.islands.push(Island::Rectangle(j.target));
    assert_eq!(j.preview(&|| false), Err(CamError::NoPath));
}

#[test]
fn cancellation_during_work_and_determinism() {
    use std::cell::Cell;

    let j = job(Operation::Pocket);
    let calls = Cell::new(0);
    assert_eq!(
        j.preview(&|| {
            calls.set(calls.get() + 1);
            calls.get() >= 30
        }),
        Err(CamError::Cancelled)
    );
    assert_eq!(j.preview(&|| false), j.preview(&|| false));
}
