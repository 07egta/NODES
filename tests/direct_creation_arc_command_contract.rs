//! Analytic acceptance fixtures for the existing direct CAD Arc adapter.
//! No command registry, scene, or curve-kernel changes are required.
use nodes::curve_geometry::{CurveGeometry, Point3, dot, norm, sub};
use nodes::direct_creation::{Axes, CreateRequest};
use nodes::model::{Curve, Value};
use std::f64::consts::{PI, TAU};
use std::sync::Arc;

const CENTER: Point3 = [11., -7., 3.];
const FRAME: Axes = Axes {
    x: [0., 1., 0.],
    y: [0., 0., 1.],
};
const RADIUS: f64 = 5.;

fn request(start_deg: f64, sweep_deg: f64) -> CreateRequest {
    CreateRequest::Arc {
        center: CENTER,
        axes: FRAME,
        radius: RADIUS,
        start_deg,
        sweep_deg,
    }
}

fn create(request: CreateRequest) -> Arc<Curve> {
    let prepared = request.prepare(&|| false).unwrap();
    let Value::Curve(curve) = prepared.into_value() else {
        panic!("expected an exact curve value");
    };
    assert!(!curve.closed, "an Arc must remain open");
    assert!(curve.geometry.is_some(), "missing native curve");
    curve
}

fn expected(angle: f64) -> Point3 {
    [
        CENTER[0],
        CENTER[1] + RADIUS * angle.cos(),
        CENTER[2] + RADIUS * angle.sin(),
    ]
}

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} != {expected} (tol {tolerance})"
    );
}

fn point_close(actual: Point3, expected: Point3) {
    close(norm(sub(actual, expected)), 0., 1e-8);
}

fn local(point: Point3) -> [f64; 2] {
    let d = sub(point, CENTER);
    close(d[0], 0., 1e-8);
    close(norm(d), RADIUS, 1e-8);
    [dot(d, FRAME.x), dot(d, FRAME.y)]
}

// Parameter is normalized but not linear in angle. Recover the signed
// sweep from consecutive evaluated radial vectors instead of assuming it.
fn check_arc(g: &CurveGeometry, start: f64, sweep: f64) {
    point_close(g.point(0.).unwrap(), expected(start));
    point_close(g.point(1.).unwrap(), expected(start + sweep));
    let mut last = local(g.point(0.).unwrap());
    let mut measured = 0.;
    for i in 1..=128 {
        let next = local(g.point(f64::from(i) / 128.).unwrap());
        let cross = last[0] * next[1] - last[1] * next[0];
        let dot = last[0] * next[0] + last[1] * next[1];
        let delta = cross.atan2(dot);
        assert!(
            delta * sweep.signum() > 0. && delta.abs() < PI / 2.,
            "unexpected angular advance {delta} for sweep {sweep}"
        );
        measured += delta;
        last = next;
    }
    close(measured, sweep, 1e-8);
    close(
        g.length_value(&|| false).unwrap(),
        RADIUS * sweep.abs(),
        1e-6,
    );
}

#[test]
fn angle_arc_wrapping_direction_and_major_sweep() {
    for (start_deg, sweep_deg) in [
        (450., 270.),
        (-450., -270.),
        (765., -225.),
        (-720., 359.5),
        (360., -359.5),
        (30., 0.5),
    ] {
        let curve = create(request(start_deg, sweep_deg));
        check_arc(
            curve.geometry.as_ref().unwrap(),
            start_deg.to_radians(),
            sweep_deg.to_radians(),
        );
    }
}

// Locate the authored intermediate point by angular progress, not by
// assuming that the parameter of that point is a knot or the midpoint.
fn check_middle(g: &CurveGeometry, start: f64, sweep: f64, middle: Point3) {
    let progress = |p| {
        let [x, y] = local(p);
        ((y.atan2(x) - start) * sweep.signum()).rem_euclid(TAU)
    };
    let target = progress(middle);
    assert!(target > 0. && target < sweep.abs());
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..48 {
        let mid = (lo + hi) / 2.;
        if progress(g.point(mid).unwrap()) < target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    point_close(g.point((lo + hi) / 2.).unwrap(), middle);
}

#[test]
fn three_point_major_arc_uses_authored_middle_and_reverses() {
    let a = [11., -2., 3.];
    let b = [11., -12., 3.];
    let c = [11., -7., 8.];
    for (points, start, sweep) in [
        ([a, b, c], 0., -3. * PI / 2.),
        ([c, b, a], PI / 2., 3. * PI / 2.),
    ] {
        let curve = create(CreateRequest::ArcThreePoints(points));
        let g = curve.geometry.as_ref().unwrap();
        check_arc(g, start, sweep);
        check_middle(g, start, sweep, b);
    }
}

#[test]
fn angle_arc_refuses_nonfinite_zero_and_full_turn_inputs() {
    for sweep in [0., -0., 360., -360., 720., -720., f64::NAN, f64::INFINITY] {
        assert!(request(0., sweep).prepare(&|| false).is_err(), "{sweep}");
    }
    for start in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(request(start, 45.).prepare(&|| false).is_err(), "{start}");
    }
    for radius in [0., -1., f64::NAN, f64::INFINITY] {
        assert!(
            CreateRequest::Arc {
                center: CENTER,
                axes: FRAME,
                radius,
                start_deg: 0.,
                sweep_deg: 45.,
            }
            .prepare(&|| false)
            .is_err(),
            "{radius}"
        );
    }
}

#[test]
fn three_point_arc_refuses_all_duplicate_pairs_and_degenerate_lines() {
    let a = [0., 0., 0.];
    let b = [1., 0., 0.];
    let c = [0., 1., 0.];
    for points in [
        [a, a, c],
        [a, b, b],
        [a, b, a],
        [a, a, a],
        [[-2., 0., 0.], b, a],
        [a, b, [2., 1e-14, 0.]],
        [a, b, [0., f64::NAN, 0.]],
        [[f64::INFINITY, 0., 0.], b, c],
    ] {
        assert!(
            CreateRequest::ArcThreePoints(points)
                .prepare(&|| false)
                .is_err(),
            "{points:?}"
        );
    }
}
