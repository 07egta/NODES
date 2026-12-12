//! Sweep1-only regression fixtures. The expected points use analytic frames, not
//! the production sweep's frame or sampled rail implementation.
use nodes::curve_geometry::CurveGeometry;
use nodes::kernel_bridge::{self as kb, BrepValue};
use nodes::model::Curve;
use std::f64::consts::FRAC_PI_2;

type P = [f64; 3];
const CORNERS: [(f64, f64); 4] = [(0.3, -0.8), (1.7, -0.8), (1.7, 0.4), (0.3, 0.4)];

fn go() -> bool {
    false
}

fn add(a: P, b: P) -> P {
    std::array::from_fn(|i| a[i] + b[i])
}

fn mul(a: P, k: f64) -> P {
    a.map(|v| v * k)
}

fn distance(a: P, b: P) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}

fn corners(at: P, u: P, v: P) -> Vec<P> {
    CORNERS
        .iter()
        .map(|&(x, y)| add(at, add(mul(u, x), mul(v, y))))
        .collect()
}

fn polyline(points: Vec<P>, closed: bool) -> Curve {
    Curve {
        points,
        closed,
        geometry: None,
    }
}

fn assert_sections(body: &BrepValue, expected: &[P], tolerance: f64) {
    assert!(body.native_is_closed(), "expected a native closed sweep");
    let edges = body.body().edges(0.005).unwrap();
    let endpoints: Vec<_> = edges
        .iter()
        .flat_map(|e| e.points.first().into_iter().chain(e.points.last()))
        .map(|p| [p.x, p.y, p.z])
        .collect();
    for &point in expected {
        let error = endpoints
            .iter()
            .map(|&p| distance(p, point))
            .fold(f64::INFINITY, f64::min);
        assert!(error < tolerance, "section corner {point:?}: {error} mm");
    }
}

#[test]
fn straight_rail_preserves_asymmetric_offset_section() {
    let a = [4., -3., 2.];
    let b = [4., -3., 22.];
    let u = [1., 0., 0.];
    let v = [0., 1., 0.];
    let start = corners(a, u, v);
    let profile = polyline(start.clone(), true);
    let rail = polyline(vec![a, b], false);
    let body = kb::sweep1(&profile, &rail, &go).unwrap();
    assert_sections(&body, &start, 1e-6);
    assert_sections(&body, &corners(b, u, v), 1e-6);
    let volume = body.volume().unwrap();
    assert!((volume - 1.4 * 1.2 * 20.).abs() < 0.05, "{volume}");
}

#[test]
fn quarter_circle_transports_section_without_spurious_tilt() {
    let radius = 20.;
    let a = [0., 0., 0.];
    let start = corners(a, [1., 0., 0.], [0., 1., 0.]);
    let profile = polyline(start.clone(), true);
    let arc = CurveGeometry::arc(
        [radius, 0., 0.],
        [-radius, 0., 0.],
        [0., 0., radius],
        0.,
        FRAC_PI_2,
    )
    .unwrap();
    let rail = kb::curve_value(arc, &go).unwrap();
    let body = kb::sweep1(&profile, &rail, &go).unwrap();
    assert_sections(&body, &start, 1e-6);
    // Exact planar parallel transport: +X becomes -Z, +Y is unchanged.
    let end = corners([radius, 0., radius], [0., 0., -1.], [0., 1., 0.]);
    assert_sections(&body, &end, 0.05);
}

#[test]
fn almost_straight_inflection_does_not_flip_the_section() {
    let start = corners([0.; 3], [1., 0., 0.], [0., 1., 0.]);
    let profile = polyline(start.clone(), true);
    let rail = polyline(
        vec![
            [0., 0., 0.],
            [0.000001, 0., 5.],
            [-0.000001, 0., 10.],
            [0.000001, 0., 15.],
            [0., 0., 20.],
        ],
        false,
    );
    let body = kb::sweep1(&profile, &rail, &go).unwrap();
    assert_sections(&body, &start, 1e-6);
    assert_sections(
        &body,
        &corners([0., 0., 20.], [1., 0., 0.], [0., 1., 0.]),
        1e-4,
    );
}

#[test]
fn helical_rail_matches_bishop_frame_at_end() {
    let radius: f64 = 20.;
    let pitch: f64 = 12.; // rise per radian, not per revolution
    let speed = radius.hypot(pitch);
    let position = |t: f64| [radius * t.cos(), radius * t.sin(), pitch * t];
    let normal = |t: f64| [-t.cos(), -t.sin(), 0.];
    let binormal = |t: f64| {
        [
            pitch * t.sin() / speed,
            -pitch * t.cos() / speed,
            radius / speed,
        ]
    };
    let start = corners(position(0.), normal(0.), binormal(0.));
    let profile = polyline(start.clone(), true);
    let rail = polyline(
        (0..=64)
            .map(|i| position(FRAC_PI_2 * f64::from(i) / 64.))
            .collect(),
        false,
    );
    let body = kb::sweep1(&profile, &rail, &go).unwrap();
    assert_sections(&body, &start, 1e-6);
    // For a circular helix, the integral of torsion is pitch * angle / speed.
    // Rotate its Frenet frame by the negative of that angle to get a Bishop frame.
    let t = FRAC_PI_2;
    let (sin, cos) = (pitch * t / speed).sin_cos();
    let u = add(mul(normal(t), cos), mul(binormal(t), -sin));
    let v = add(mul(normal(t), sin), mul(binormal(t), cos));
    assert_sections(&body, &corners(position(t), u, v), 0.08);
}
