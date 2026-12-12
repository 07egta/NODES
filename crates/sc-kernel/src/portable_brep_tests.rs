//! Portable B-rep import (#261): exact records from Rhino/STEP snapshots become kernel bodies.
use crate::{KernelError, from_portable_brep, measure};
use solidcraft_geom::brep::{Brep, Curve, Edge, EdgeUse, Face, Frame, Shell, Surface};
use std::f64::consts::{PI, TAU};

fn frame_at(origin: [f64; 3]) -> Frame {
    Frame { origin, x_axis: [1., 0., 0.], y_axis: [0., 1., 0.] }
}

fn circle(origin: [f64; 3], radius: f64, vertex: u32) -> Edge {
    Edge { vertices: [vertex, vertex], curve: Curve::CircleArc { frame: frame_at(origin), radius, angle: [0., TAU] } }
}

fn uses(edge: u32, forward: bool) -> EdgeUse {
    EdgeUse { edge, forward }
}

/// A cylinder (`r0 == r1`) or cone frustum from `r0` at z = 0 to `r1` at z = `h`, with a seam at
/// angle 0: one lateral face (the seam used twice), plus the two planar caps.
fn turned(r0: f64, r1: f64, h: f64) -> Brep {
    let seam = Edge { vertices: [0, 1], curve: Curve::Line { start: [r0, 0., 0.], end: [r1, 0., h] } };
    let edges = vec![circle([0.; 3], r0, 0), circle([0., 0., h], r1, 1), seam];
    let side = if r0 == r1 {
        Surface::Cylinder { frame: frame_at([0.; 3]), radius: r0, angle: [0., TAU], height: [0., h] }
    } else {
        Surface::Cone { frame: frame_at([0.; 3]), radius_at_origin: r0, half_angle: ((r1 - r0) / h).atan(), angle: [0., TAU], height: [0., h] }
    };
    let faces = vec![
        Face { loops: vec![vec![uses(0, true), uses(2, true), uses(1, false), uses(2, false)]], surface: side, forward: true },
        Face {
            loops: vec![vec![uses(0, false)]],
            surface: Surface::Plane { origin: [0.; 3], u_axis: [1., 0., 0.], v_axis: [0., -1., 0.] },
            forward: true,
        },
        Face {
            loops: vec![vec![uses(1, true)]],
            surface: Surface::Plane { origin: [0., 0., h], u_axis: [1., 0., 0.], v_axis: [0., 1., 0.] },
            forward: true,
        },
    ];
    Brep { version: solidcraft_geom::brep::VERSION, shells: vec![Shell { vertices: vec![[r0, 0., 0.], [r1, 0., h]], edges, faces }] }
}

/// One open rectangular sheet in the XY plane.
fn sheet(width: f64, height: f64) -> Brep {
    let vertices = vec![[0., 0., 0.], [width, 0., 0.], [width, height, 0.], [0., height, 0.]];
    let edges = (0..4)
        .map(|i| {
            let (a, b) = (vertices[i], vertices[(i + 1) % 4]);
            Edge { vertices: [i as u32, ((i + 1) % 4) as u32], curve: Curve::Line { start: a, end: b } }
        })
        .collect();
    let face = Face {
        loops: vec![(0..4).map(|edge| uses(edge, true)).collect()],
        surface: Surface::Plane { origin: [0.; 3], u_axis: [1., 0., 0.], v_axis: [0., 1., 0.] },
        forward: true,
    };
    Brep { version: solidcraft_geom::brep::VERSION, shells: vec![Shell { vertices, edges, faces: vec![face] }] }
}

fn assert_close(got: f64, want: f64, relative: f64, label: &str) {
    assert!((got - want).abs() <= relative * want.abs().max(1.0), "{label}: {got} against {want}");
}

fn assert_japanese_rejection(result: crate::Result<crate::Body>) {
    let error = result.expect_err("the portable record must be rejected");
    assert!(matches!(error, KernelError::Invalid(_)), "{error}");
    let message = error.to_string();
    assert!(message.contains("移植可能なB-rep"), "expected a Japanese diagnostic, got {message}");
}

#[test]
fn portable_cylinder_import_is_closed_with_pi_r_squared_h_volume() {
    let (radius, height) = (10.0, 30.0);
    let body = from_portable_brep(turned(radius, radius, height)).expect("a closed analytic cylinder imports");
    assert_eq!(body.shell_count(), 1);
    assert_eq!(body.face_count(), 3, "lateral seam face and two caps");
    assert_eq!(body.edge_count(), 3, "two closed circles and the seam");
    assert_eq!(body.vertex_count(), 2);
    assert!(body.validity().is_empty(), "{:?}", body.validity());

    let measured = measure(&body).expect("the imported body measures");
    assert_close(measured.volume, PI * radius * radius * height, 1e-4, "volume");
    assert_close(measured.area, 2.0 * PI * radius * height + 2.0 * PI * radius * radius, 1e-4, "area");
    assert_eq!((measured.shells, measured.faces), (1, 3));
}

#[test]
fn portable_cone_frustum_import_keeps_analytic_cone_measures() {
    let (bottom, top, height) = (1.0, 2.0, 4.0);
    let body = from_portable_brep(turned(bottom, top, height)).expect("a closed analytic cone frustum imports");
    assert_eq!(body.face_count(), 3);
    assert_eq!(body.edge_count(), 3);
    assert!(body.validity().is_empty(), "{:?}", body.validity());

    let slant = (height * height + (top - bottom).powi(2)).sqrt();
    let volume = PI * height / 3.0 * (bottom * bottom + bottom * top + top * top);
    let area = PI * (bottom + top) * slant + PI * (bottom * bottom + top * top);
    let measured = measure(&body).expect("the imported frustum measures");
    assert_close(measured.volume, volume, 1e-4, "frustum volume");
    assert_close(measured.area, area, 1e-4, "frustum area");
}

#[test]
fn portable_planar_sheet_import_keeps_its_area() {
    let (width, height) = (2.0, 3.0);
    let body = from_portable_brep(sheet(width, height)).expect("an open planar sheet imports");
    assert_eq!(body.face_count(), 1);
    assert_eq!(body.edge_count(), 4);
    assert_eq!(body.vertex_count(), 4);
    let measured = measure(&body).expect("the imported sheet measures");
    assert_close(measured.area, width * height, 1e-9, "sheet area");
    assert!(measured.volume.abs() <= 1e-9, "an open sheet encloses no volume: {}", measured.volume);
}

#[test]
fn portable_invalid_edge_index_returns_a_japanese_error() {
    let mut broken = turned(5.0, 5.0, 10.0);
    broken.shells[0].faces[0].loops[0][0].edge = u32::MAX;
    assert_japanese_rejection(from_portable_brep(broken));
}

#[test]
fn portable_unclamped_spline_returns_a_japanese_error_without_panicking() {
    let mut broken = sheet(2.0, 3.0);
    // Structurally valid (ordered knots, degree 1), but its ends are not clamped: the kernel
    // adapter cannot evaluate this domain, so the import must refuse it instead of approximating.
    broken.shells[0].edges[0].curve = Curve::Spline { knots: vec![0., 1., 2., 3., 4.], points: vec![[0., 0., 0.], [1., 0., 0.], [2., 0., 0.]] };
    broken.validate().expect("the portable record itself is structurally valid");
    assert_japanese_rejection(from_portable_brep(broken));
}

#[test]
fn portable_partial_periodic_cylinder_returns_a_japanese_error() {
    let mut broken = turned(5.0, 5.0, 10.0);
    broken.shells[0].faces[0].surface = Surface::Cylinder { frame: frame_at([0.; 3]), radius: 5.0, angle: [0., TAU * 0.75], height: [0., 10.0] };
    broken.validate().expect("a partial angular range is structurally valid");
    assert_japanese_rejection(from_portable_brep(broken));
}
