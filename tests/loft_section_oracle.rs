//! Loft audit: analytic input sections, independently evaluated native surface splines.
//! Run with cargo test --locked --test loft_section_oracle -- --nocapture.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::kernel_bridge as kb;
use nodes::model::{Curve, NodeKind, Value};
use nodes::nurbs_nodes;
use solidcraft_geom::brep::{Brep, Surface};
use std::f64::consts::{FRAC_PI_2, TAU};
use std::sync::Arc;

const EXACT: f64 = 1e-7;
// Native curved sections are currently fitted with polynomial cubics, not exact conics.
// This is a fixture-specific sampled tolerance in mm, not a kernel accuracy guarantee.
const CIRCLE_LIMIT: f64 = 0.005;

fn go() -> bool {
    false
}

fn polyline(points: Vec<[f64; 3]>, closed: bool) -> Curve {
    kb::curve_value(
        CurveGeometry::nurbs(NurbsCurve::polyline(points, closed).unwrap()),
        &go,
    )
    .unwrap()
}

fn quadratic_line(z: f64) -> Curve {
    kb::curve_value(
        CurveGeometry::nurbs(
            NurbsCurve::new(
                2,
                vec![[0., 0., z], [4., 0., z], [8., 0., z]],
                vec![1.; 3],
                vec![0., 0., 0., 1., 1., 1.],
            )
            .unwrap(),
        ),
        &go,
    )
    .unwrap()
}

fn rectangle(z: f64, shift: usize, reverse: bool) -> Curve {
    let mut points = vec![[0., 0., z], [8., 0., z], [8., 4., z], [0., 4., z]];
    points.rotate_left(shift);
    if reverse {
        points.reverse();
    }
    polyline(points, true)
}

fn circle(z: f64, seam: f64, sweep: f64) -> Curve {
    let geometry =
        CurveGeometry::arc([0., 0., z], [8., 0., 0.], [0., 8., 0.], seam, sweep).unwrap();
    kb::curve_value(geometry, &go).unwrap()
}

fn loft_sheet(curves: [Curve; 3]) -> Brep {
    let values = curves.map(|curve| Value::Curve(Arc::new(curve)));
    let result = nurbs_nodes::run_list(NodeKind::ExactLoftSurface, &[&values], &go).unwrap();
    let [Value::Brep(body)] = result.as_slice() else {
        panic!("ExactLoftSurface must return one B-rep");
    };
    assert!(!body.native_is_closed(), "a sheet must not be capped");
    body.body().inspection_topology().unwrap().0
}

// Independent Cox-de Boor basis, not a call into the production curve/surface evaluator.
// The native adapter exports clamped knot vectors; explicitly handle the right endpoint.
fn basis(knots: &[f64], count: usize, fraction: f64) -> Vec<f64> {
    let degree = knots.len() - count - 1;
    let lo = knots[degree];
    let hi = knots[count];
    assert!(hi > lo);
    if fraction == 1. {
        let mut values = vec![0.; count];
        values[count - 1] = 1.;
        return values;
    }
    let t = lo + fraction * (hi - lo);
    let mut values: Vec<f64> = knots
        .windows(2)
        .map(|span| if span[0] <= t && t < span[1] { 1. } else { 0. })
        .collect();
    for p in 1..=degree {
        values = values
            .windows(2)
            .enumerate()
            .map(|(i, pair)| {
                let left = knots[i + p] - knots[i];
                let right = knots[i + p + 1] - knots[i + 1];
                let a = if left > 0. {
                    (t - knots[i]) / left * pair[0]
                } else {
                    0.
                };
                let b = if right > 0. {
                    (knots[i + p + 1] - t) / right * pair[1]
                } else {
                    0.
                };
                a + b
            })
            .collect();
    }
    assert_eq!(values.len(), count);
    values
}

fn sample(surface: &Surface, u: f64, v: f64) -> [f64; 3] {
    // The smooth three-section path constructs polynomial tensor-product B-splines.
    // A ruled fallback is not accepted as proof of smooth-section interpolation.
    let Surface::Spline {
        u_knots,
        v_knots,
        points,
    } = surface
    else {
        panic!("expected native polynomial spline face, got {surface:?}");
    };
    let bu = basis(u_knots, points.len(), u);
    let bv = basis(v_knots, points[0].len(), v);
    let mut result = [0.; 3];
    for (row, a) in points.iter().zip(bu) {
        for (point, b) in row.iter().zip(&bv) {
            for (out, coordinate) in result.iter_mut().zip(point) {
                *out += a * b * coordinate;
            }
        }
    }
    assert!(result.iter().all(|x| x.is_finite()));
    result
}

fn xy_error(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn surfaces(brep: &Brep) -> Vec<&Surface> {
    brep.shells
        .iter()
        .flat_map(|shell| shell.faces.iter().map(|face| &face.surface))
        .collect()
}

fn record(name: &str, section: &[f64; 3], pairing: f64, limit: f64) {
    println!(
        "{name}: sampled section max residuals (mm) = {section:?}; max XY pairing residual (mm) = {pairing:.12e}; limit = {limit:.12e}"
    );
    assert!(
        section.iter().all(|e| *e <= limit) && pairing <= limit,
        "{name}: section={section:?}, pairing={pairing}, limit={limit}"
    );
}

#[test]
fn open_sections_reverse_and_different_nurbs_control_counts() {
    // The same straight segment at z=0,3,10, represented as a degree-one line,
    // a degree-two Bezier with three controls, and a reversed two-span polyline.
    // The expected sheet is [0,8] x {0} x [0,10], independent of its knot layout.
    let b = loft_sheet([
        polyline(vec![[0., 0., 0.], [8., 0., 0.]], false),
        quadratic_line(3.),
        polyline(vec![[8., 0., 10.], [4., 0., 10.], [0., 0., 10.]], false),
    ]);
    let faces = surfaces(&b);
    assert_eq!(faces.len(), 2, "smooth sheet, two matched spans");
    let mut residual = [0_f64; 3];
    let mut pairing = 0_f64;
    let mut intervals = Vec::new();
    for face in faces {
        let a = sample(face, 0., 0.);
        let b = sample(face, 1., 0.);
        intervals.push([a[0].min(b[0]), a[0].max(b[0])]);
        for i in 0..=64 {
            let u = f64::from(i) / 64.;
            let reference = sample(face, u, 0.);
            for (j, (v, z)) in [(0., 0.), (0.3, 3.), (1., 10.)].into_iter().enumerate() {
                let p = sample(face, u, v);
                let error = p[1].abs().max((p[2] - z).abs());
                let bound_error = (-p[0]).max(p[0] - 8.).max(0.);
                residual[j] = residual[j].max(error.max(bound_error));
                pairing = pairing.max(xy_error(p, reference));
            }
        }
    }
    intervals.sort_by(|a, b| a[0].total_cmp(&b[0]));
    for (actual, expected) in intervals.iter().zip([[0., 4.], [4., 8.]]) {
        assert!((actual[0] - expected[0]).abs() <= EXACT);
        assert!((actual[1] - expected[1]).abs() <= EXACT);
    }
    record("open/reversed/mixed controls", &residual, pairing, EXACT);
}

#[test]
fn closed_sections_align_seams_and_winding() {
    let b = loft_sheet([
        rectangle(0., 0, false),
        rectangle(3., 1, true),
        rectangle(10., 2, false),
    ]);
    let faces = surfaces(&b);
    assert_eq!(faces.len(), 4, "smooth sheet, four rectangle sides");
    let mut residual = [0_f64; 3];
    let mut pairing = 0_f64;
    let mut sides = Vec::new();
    for face in faces {
        let middle = sample(face, 0.5, 0.);
        let candidates = [
            middle[0].abs(),
            (middle[0] - 8.).abs(),
            middle[1].abs(),
            (middle[1] - 4.).abs(),
        ];
        let side = (0..4)
            .min_by(|&a, &b| candidates[a].total_cmp(&candidates[b]))
            .unwrap();
        sides.push(side);
        let ends = [sample(face, 0., 0.), sample(face, 1., 0.)];
        let axis = usize::from(side < 2);
        let length = if axis == 0 { 8. } else { 4. };
        assert!(ends[0][axis].min(ends[1][axis]).abs() <= EXACT);
        assert!((ends[0][axis].max(ends[1][axis]) - length).abs() <= EXACT);
        for i in 0..=64 {
            let u = f64::from(i) / 64.;
            let reference = sample(face, u, 0.);
            for (j, (v, z)) in [(0., 0.), (0.3, 3.), (1., 10.)].into_iter().enumerate() {
                let p = sample(face, u, v);
                let boundary = match side {
                    0 => p[0].abs(),
                    1 => (p[0] - 8.).abs(),
                    2 => p[1].abs(),
                    _ => (p[1] - 4.).abs(),
                };
                let bounds = (-p[axis]).max(p[axis] - length).max(0.);
                residual[j] = residual[j].max(boundary.max(bounds).max((p[2] - z).abs()));
                pairing = pairing.max(xy_error(p, reference));
            }
        }
    }
    sides.sort_unstable();
    assert_eq!(sides, [0, 1, 2, 3]);
    record("closed rectangle/seam/winding", &residual, pairing, EXACT);
}

#[test]
fn circular_sections_report_native_curve_fitting_error() {
    let b = loft_sheet([
        circle(0., 0., TAU),
        circle(5., FRAC_PI_2, -TAU),
        circle(10., 2. * FRAC_PI_2, TAU),
    ]);
    let faces = surfaces(&b);
    assert_eq!(faces.len(), 4, "one smooth face per quarter");
    let mut residual = [0_f64; 3];
    let mut pairing = 0_f64;
    for face in faces {
        for i in 0..=128 {
            let u = f64::from(i) / 128.;
            let reference = sample(face, u, 0.);
            for (j, (v, z)) in [(0., 0.), (0.5, 5.), (1., 10.)].into_iter().enumerate() {
                let p = sample(face, u, v);
                let radial = (p[0].hypot(p[1]) - 8.).abs();
                residual[j] = residual[j].max(radial.hypot(p[2] - z));
                pairing = pairing.max(xy_error(p, reference));
            }
        }
    }
    record(
        "closed circle/seam/winding",
        &residual,
        pairing,
        CIRCLE_LIMIT,
    );
}

#[test]
fn solid_loft_of_shifted_rectangles_preserves_prism_volume() {
    let a = rectangle(0., 0, false);
    let b = rectangle(3., 1, true);
    let c = rectangle(10., 2, false);
    for smooth in [false, true] {
        let body = kb::loft(&[&a, &b, &c], smooth, &go).unwrap();
        assert!(body.native_is_closed(), "solid Loft must be closed");
        let volume_error = (body.volume().unwrap() - 320.).abs();
        println!("solid loft smooth={smooth}: volume error (mm^3)={volume_error:.12e}");
        assert!(volume_error <= 1e-4);
    }
}
