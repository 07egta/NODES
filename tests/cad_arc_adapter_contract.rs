//! Analytic Arc adapter acceptance on the unmerged #1133 API.
//! This is not a GUI command, picking, scene, or NURBS-kernel test harness.

use nodes::curve_geometry::CurveGeometry;
use nodes::direct_creation::{Axes, CreateRequest};
use nodes::kernel_bridge::tol;
use nodes::model::Value;
use std::f64::consts::TAU;

type Point = [f64; 3];

const CENTER: Point = [11., -23., 7.];
const RADIUS: f64 = 4.;
const FRAME: Axes = Axes {
    x: [0.6, 0.8, 0.],
    y: [0., 0., 1.],
};
const EPS: f64 = 1e-7;

fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}

fn dot(a: Point, b: Point) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= EPS,
        "actual {actual}, expected {expected}"
    );
}

fn point_near(actual: Point, expected: Point) {
    for (a, b) in actual.into_iter().zip(expected) {
        near(a, b);
    }
}

fn analytic_point(deg: f64) -> Point {
    let (s, c) = deg.to_radians().sin_cos();
    std::array::from_fn(|i| CENTER[i] + RADIUS * (c * FRAME.x[i] + s * FRAME.y[i]))
}

fn angular_request(start_deg: f64, sweep_deg: f64) -> CreateRequest {
    CreateRequest::Arc {
        center: CENTER,
        axes: FRAME,
        radius: RADIUS,
        start_deg,
        sweep_deg,
    }
}

fn prepare_curve(request: CreateRequest) -> CurveGeometry {
    let Value::Curve(c) = request.prepare(&|| false).unwrap().into_value() else {
        panic!("expected native curve, not a mesh or preview-only polyline");
    };
    assert!(!c.closed, "an Arc is not a Circle");
    let g = c.geometry.as_ref().expect("native geometry");
    assert!(g.as_nurbs().is_some());
    g.clone()
}

// Independent circle equation in the fixture's known oriented frame.
// Do not assume that rational NURBS parameter equals polar angle.
fn polar(p: Point) -> [f64; 2] {
    let d = sub(p, CENTER);
    let x = dot(d, FRAME.x);
    let y = dot(d, FRAME.y);
    near(dot(d, d), RADIUS * RADIUS);
    near(x.hypot(y), RADIUS);
    near(dot(d, [0.8, -0.6, 0.]), 0.);
    [x, y]
}

fn signed_delta(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] * b[1] - a[1] * b[0]).atan2(a[0] * b[0] + a[1] * b[1])
}

fn assert_arc(g: &CurveGeometry, start: f64, sweep: f64) {
    point_near(g.point(0.).unwrap(), analytic_point(start));
    point_near(g.point(1.).unwrap(), analytic_point(start + sweep));

    let mut previous = polar(g.point(0.).unwrap());
    let mut total = 0.;
    for i in 1..=64 {
        let p = polar(g.point(f64::from(i) / 64.).unwrap());
        let delta = signed_delta(previous, p);
        assert!(
            delta * sweep.signum() > 0.,
            "backtracking or collapsed sample at {i}: {delta}"
        );
        total += delta;
        previous = p;
    }
    near(total, sweep.to_radians());
    near(
        g.length_value(&|| false).unwrap(),
        RADIUS * sweep.to_radians().abs(),
    );
}

#[test]
fn oriented_angles_preserve_major_sweeps_and_wrapped_starts() {
    for (start, sweep) in [
        (35., 270.),
        (35., -270.),
        (350., 125.),
        (10., -125.),
        (-710., 155.),
        (755., -155.),
        (10., 359.),
        (10., -359.),
        (20., 0.5),
        (20., -0.5),
    ] {
        let g = prepare_curve(angular_request(start, sweep));
        assert_arc(&g, start, sweep);
    }
}

// Independently locate the intermediate point by monotone directed angle;
// do not assume it lies at t=0.5 or use the production closest-point solver.
fn assert_middle(g: &CurveGeometry, start: f64, middle: f64, sweep: f64) {
    let origin = polar(analytic_point(start));
    let direction = sweep.signum();
    let wanted = ((middle - start).to_radians() * direction).rem_euclid(TAU);
    assert!(wanted > 0. && wanted < sweep.to_radians().abs());
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..48 {
        let t = (lo + hi) * 0.5;
        let p = polar(g.point(t).unwrap());
        let traveled = (signed_delta(origin, p) * direction).rem_euclid(TAU);
        if traveled < wanted {
            lo = t;
        } else {
            hi = t;
        }
    }
    point_near(g.point((lo + hi) * 0.5).unwrap(), analytic_point(middle));
}

#[test]
fn ordered_three_points_select_the_correct_complement_and_direction() {
    for (start, middle, sweep) in [
        (20., 140., 270.),
        (290., 140., -270.),
        (300., 340., 90.),
        (30., 340., -90.),
    ] {
        let g = prepare_curve(CreateRequest::ArcThreePoints([
            analytic_point(start),
            analytic_point(middle),
            analytic_point(start + sweep),
        ]));
        assert_arc(&g, start, sweep);
        assert_middle(&g, start, middle, sweep);
    }
}

#[test]
fn invalid_angle_boundaries_are_rejected_without_a_prepared_value() {
    let cutoff = tol::ANGLE.to_degrees();
    for sweep in [
        0.,
        -0.,
        cutoff,
        -cutoff,
        cutoff * 0.5,
        360.,
        -360.,
        361.,
        -361.,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ] {
        assert!(
            angular_request(10., sweep).prepare(&|| false).is_err(),
            "invalid sweep accepted: {sweep}"
        );
    }
    for start in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(angular_request(start, 90.).prepare(&|| false).is_err());
    }
}

#[test]
fn invalid_radius_axes_and_three_point_degeneracies_are_rejected() {
    for radius in [0., -1., f64::NAN, f64::INFINITY] {
        assert!(
            CreateRequest::Arc {
                center: CENTER,
                axes: FRAME,
                radius,
                start_deg: 0.,
                sweep_deg: 90.,
            }
            .prepare(&|| false)
            .is_err()
        );
    }
    for axes in [
        Axes {
            x: FRAME.x,
            y: FRAME.x,
        },
        Axes {
            x: [0.; 3],
            y: FRAME.y,
        },
        Axes {
            x: [f64::NAN, 0., 0.],
            y: FRAME.y,
        },
    ] {
        assert!(
            CreateRequest::Arc {
                center: CENTER,
                axes,
                radius: RADIUS,
                start_deg: 0.,
                sweep_deg: 90.,
            }
            .prepare(&|| false)
            .is_err()
        );
    }

    let a = [0., 0., 0.];
    let b = [1., 0., 0.];
    let c = [0., 1., 0.];
    for points in [
        [a, a, c],
        [a, b, b],
        [a, b, a],
        [a, b, [2., 0., 0.]],
        [a, b, [2., 1e-14, 0.]],
        [a, b, [f64::NAN, 1., 0.]],
        [a, b, [f64::INFINITY, 1., 0.]],
    ] {
        assert!(
            CreateRequest::ArcThreePoints(points)
                .prepare(&|| false)
                .is_err(),
            "degenerate three-point arc accepted: {points:?}"
        );
    }
}

#[test]
fn cancelled_arc_preparation_never_returns_a_value() {
    for request in [
        angular_request(35., -270.),
        CreateRequest::ArcThreePoints([
            analytic_point(20.),
            analytic_point(140.),
            analytic_point(290.),
        ]),
    ] {
        assert!(request.prepare(&|| true).is_err());
    }
}
