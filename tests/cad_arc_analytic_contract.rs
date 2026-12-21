//! Analytic acceptance fixtures for the existing direct-creation adapter (#1133).
//! This is not a GUI command-session test and does not introduce new Arc modes.
use nodes::curve_geometry::{CurveGeometry, Point3};
use nodes::direct_creation::{Axes, CreateRequest};
use nodes::model::Value;

const CENTER: Point3 = [7., -3., 11.];
const AXES: Axes = Axes {
    x: [0., 1., 0.],
    y: [0., 0., 1.],
};
const RADIUS: f64 = 4.;

fn dot(a: Point3, b: Point3) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn offset(p: Point3) -> Point3 {
    std::array::from_fn(|i| p[i] - CENTER[i])
}

fn at(deg: f64) -> Point3 {
    let (s, c) = deg.to_radians().sin_cos();
    std::array::from_fn(|i| CENTER[i] + RADIUS * (c * AXES.x[i] + s * AXES.y[i]))
}

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} != {expected} (tolerance {tolerance})"
    );
}

fn point_close(actual: Point3, expected: Point3) {
    for (a, b) in actual.into_iter().zip(expected) {
        close(a, b, 1e-9);
    }
}

fn angle(p: Point3) -> f64 {
    let d = offset(p);
    dot(d, AXES.y).atan2(dot(d, AXES.x))
}

fn arc(start_deg: f64, sweep_deg: f64) -> CreateRequest {
    CreateRequest::Arc {
        center: CENTER,
        axes: AXES,
        radius: RADIUS,
        start_deg,
        sweep_deg,
    }
}

// Independently measure signed angular increments in the analytic plane.
// Do not assume that a rational curve's normalized parameter is an angle.
fn check_trace(g: &CurveGeometry, start: f64, sweep: f64) {
    point_close(g.point(0.).unwrap(), at(start));
    point_close(g.point(1.).unwrap(), at(start + sweep));
    let mut previous = angle(g.point(0.).unwrap());
    let mut total = 0.;
    for i in 1..=128 {
        let p = g.point(f64::from(i) / 128.).unwrap();
        let d = offset(p);
        close(d[0], 0., 1e-9);
        close(dot(d, d), RADIUS * RADIUS, 1e-8);
        let next = angle(p);
        let (s, c) = (next - previous).sin_cos();
        let increment = s.atan2(c);
        assert!(increment * sweep.signum() > 0.);
        total += increment;
        previous = next;
    }
    close(total, sweep.to_radians(), 1e-9);
    close(
        g.length_value(&|| false).unwrap(),
        RADIUS * sweep.to_radians().abs(),
        1e-6,
    );
}

fn check_request(request: &CreateRequest, start: f64, sweep: f64, through: Option<f64>) {
    let prepared = request.prepare(&|| false).unwrap();
    let Value::Curve(curve) = prepared.into_value() else {
        panic!("expected a native circular arc");
    };
    assert!(!curve.closed);
    let g = curve.geometry.as_ref().expect("native exact geometry");
    check_trace(g, start, sweep);
    if let Some(middle) = through {
        // Search for the authored intermediate angle without assuming
        // uniform angular parameterization. It must lie strictly inside.
        let direction = sweep.signum();
        let progress = |theta: f64| {
            ((theta - start.to_radians()) * direction).rem_euclid(std::f64::consts::TAU)
        };
        let target = progress(middle.to_radians());
        assert!(target > 0. && target < sweep.to_radians().abs());
        let (mut lo, mut hi) = (0., 1.);
        for _ in 0..48 {
            let mid = (lo + hi) * 0.5;
            if progress(angle(g.point(mid).unwrap())) < target {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        point_close(g.point((lo + hi) * 0.5).unwrap(), at(middle));
    }
}

#[test]
fn signed_major_sweeps_and_wrapped_start_angles() {
    for (start, sweep) in [(390., 225.), (-390., -225.), (45., 359.), (45., -359.)] {
        check_request(&arc(start, sweep), start, sweep, None);
    }
}

#[test]
fn ordered_three_points_select_the_major_arc_and_reverse_it() {
    for (start, middle, end, sweep) in [(0., -90., 90., -270.), (90., -90., 0., 270.)] {
        let request = CreateRequest::ArcThreePoints([at(start), at(middle), at(end)]);
        check_request(&request, start, sweep, Some(middle));
    }
}

#[test]
fn reject_invalid_signed_sweeps_and_nonfinite_start() {
    for sweep in [
        0.,
        -0.,
        f64::MIN_POSITIVE,
        -f64::MIN_POSITIVE,
        360.,
        -360.,
        361.,
        -361.,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ] {
        assert!(arc(0., sweep).prepare(&|| false).is_err(), "sweep={sweep}");
    }
    for start in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(arc(start, 90.).prepare(&|| false).is_err());
    }
}

#[test]
fn reject_arc_specific_bad_radius_and_frame() {
    for radius in [0., -1., f64::NAN, f64::INFINITY] {
        let request = CreateRequest::Arc {
            center: CENTER,
            axes: AXES,
            radius,
            start_deg: 0.,
            sweep_deg: 90.,
        };
        assert!(request.prepare(&|| false).is_err());
    }
    let request = CreateRequest::Arc {
        center: CENTER,
        axes: Axes {
            x: AXES.x,
            y: AXES.x,
        },
        radius: RADIUS,
        start_deg: 0.,
        sweep_deg: 90.,
    };
    assert!(request.prepare(&|| false).is_err());
}

#[test]
fn reject_three_point_duplicates_and_near_collinearity() {
    let a = at(0.);
    let b = at(90.);
    for points in [
        [a, a, b],
        [a, b, b],
        [a, b, a],
        [[0.; 3], [1., 0., 0.], [2., 1e-14, 0.]],
        [a, b, [f64::NAN, 0., 0.]],
    ] {
        assert!(
            CreateRequest::ArcThreePoints(points)
                .prepare(&|| false)
                .is_err()
        );
    }
}

#[test]
fn cancellation_refuses_both_arc_modes() {
    for request in [
        arc(30., -225.),
        CreateRequest::ArcThreePoints([at(0.), at(-90.), at(90.)]),
    ] {
        assert!(request.prepare(&|| true).is_err());
    }
}
