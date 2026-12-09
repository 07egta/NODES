//! Regression fixtures for existing straight extrusion nodes, not a new extrusion implementation.
use nodes::{
    engine::{Evaluation, Evaluator},
    kernel_bridge::{self, BrepValue},
    model::{DataType, Graph, Mesh, NodeKind as K, Value},
};

const EPS: f64 = 1e-6;
const WIDTH: f64 = 8.;
const DEPTH: f64 = 6.;
const HEIGHT: f64 = 5.;

#[derive(Clone, Copy)]
enum Profile {
    Line,
    Rectangle,
    TiltedRectangle,
}

fn node(g: &mut Graph, kind: K, params: &[(&str, f64)]) -> u64 {
    let id = g.add(kind, [0.; 2]).unwrap();
    for &(key, value) in params {
        g.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    id
}

fn graph(kind: K, profile: Profile, height: f64) -> (Graph, u64) {
    let mut g = Graph::default();
    let profile_id = match profile {
        Profile::Line => {
            let a = node(&mut g, K::Point, &[("x", 1.), ("y", 2.), ("z", 3.)]);
            let b = node(&mut g, K::Point, &[("x", 9.), ("y", 2.), ("z", 3.)]);
            let line = node(&mut g, K::CurveLine, &[]);
            g.connect(a, line, "a").unwrap();
            g.connect(b, line, "b").unwrap();
            line
        }
        Profile::Rectangle | Profile::TiltedRectangle => {
            let rect = node(&mut g, K::Rectangle, &[("width", WIDTH), ("depth", DEPTH)]);
            if matches!(profile, Profile::TiltedRectangle) {
                let rotation = node(&mut g, K::Rotate, &[("axis", 1.), ("angle", 30.)]);
                g.connect(rect, rotation, "geometry").unwrap();
                rotation
            } else {
                rect
            }
        }
    };
    // A connected signed Number exercises the actual graph input validation,
    // not only the UI slider or the private implementation.
    let distance = node(&mut g, K::Number, &[("value", height)]);
    let params: &[(&str, f64)] = if kind == K::Extrude {
        &[("layers", 3.)]
    } else {
        &[]
    };
    let extrusion = node(&mut g, kind, params);
    g.connect(profile_id, extrusion, "curve").unwrap();
    g.connect(distance, extrusion, "height").unwrap();
    g.validate().unwrap();
    (g, extrusion)
}

fn evaluate(kind: K, profile: Profile, height: f64) -> (Evaluation, u64) {
    let (g, id) = graph(kind, profile, height);
    (Evaluator::default().evaluate(&g, &|| false), id)
}

fn one(e: &Evaluation, id: u64) -> &Value {
    let mut values = e.outputs[&id].as_ref().unwrap().branches.values().flatten();
    let first = values.next().expect("missing extrusion result");
    assert!(values.next().is_none(), "expected exactly one result");
    first
}

fn rejected(kind: K, profile: Profile, height: f64, diagnostic: &str) {
    let (e, id) = evaluate(kind, profile, height);
    let error = e.outputs[&id].as_ref().expect_err("unexpected geometry");
    assert!(error.contains(diagnostic), "{kind:?}: {error}");
}

fn near(actual: f64, expected: f64) {
    assert!(
        actual.is_finite() && (actual - expected).abs() <= EPS,
        "{actual} != {expected}"
    );
}

fn point_near(actual: [f64; 3], expected: [f64; 3]) {
    for (a, b) in actual.into_iter().zip(expected) {
        near(a, b);
    }
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn projected_extent(mesh: &Mesh, axis: [f64; 3], lo: f64, hi: f64) {
    assert!(!mesh.vertices.is_empty());
    let (actual_lo, actual_hi) = mesh
        .vertices
        .iter()
        .map(|p| dot(*p, axis))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| {
            (a.min(p), b.max(p))
        });
    near(actual_lo, lo);
    near(actual_hi, hi);
}

fn signed_volume(mesh: &Mesh) -> f64 {
    mesh.triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| mesh.vertices[i as usize]);
            dot(a, cross(b, c)) / 6.
        })
        .sum()
}

fn check_closed_prism(body: &BrepValue, x: [f64; 3], z: [f64; 3], height: f64) {
    assert!(
        body.native_is_closed(),
        "native B-rep must have closed shells"
    );
    assert!(body.mesh_is_watertight(), "preview must be watertight");
    assert!(body.is_closed());
    let mesh = body.preview();
    projected_extent(mesh, x, -WIDTH / 2., WIDTH / 2.);
    projected_extent(mesh, [0., 1., 0.], -DEPTH / 2., DEPTH / 2.);
    projected_extent(mesh, z, height.min(0.), height.max(0.));
    near(body.volume().unwrap(), WIDTH * DEPTH * height.abs());
    near(signed_volume(mesh).abs(), WIDTH * DEPTH * height.abs());
}

#[test]
fn node_contract_separates_mesh_surface_and_native_brep() {
    for (kind, expected) in [
        (K::Extrude, DataType::Mesh),
        (K::SurfaceExtrude, DataType::Surface),
        (K::ExactExtrude, DataType::Brep),
    ] {
        let spec = kind.spec();
        assert_eq!(spec.output, expected);
        assert!(
            spec.inputs
                .iter()
                .any(|p| p.key == "curve" && p.kind == DataType::Curve)
        );
        assert!(
            spec.inputs
                .iter()
                .any(|p| p.key == "height" && p.kind == DataType::Number)
        );
        // The public GH direction-vector input is not exposed by these nodes.
        assert!(!spec.inputs.iter().any(|p| p.key == "direction"));
    }
}

#[test]
fn mesh_extrusion_caps_closed_xy_rectangle() {
    let (e, id) = evaluate(K::Extrude, Profile::Rectangle, HEIGHT);
    let Value::Mesh(mesh) = one(&e, id) else {
        panic!("mesh expected");
    };
    projected_extent(mesh, [1., 0., 0.], -4., 4.);
    projected_extent(mesh, [0., 1., 0.], -3., 3.);
    projected_extent(mesh, [0., 0., 1.], 0., HEIGHT);
    assert!(kernel_bridge::is_watertight(mesh));
    near(signed_volume(mesh), 240.);
}

#[test]
fn surface_extrusion_of_open_line_has_four_exact_corners_and_no_caps() {
    let (e, id) = evaluate(K::SurfaceExtrude, Profile::Line, HEIGHT);
    let Value::Surface(surface) = one(&e, id) else {
        panic!("mathematical surface expected");
    };
    for u in [0., 0.25, 0.5, 1.] {
        for v in [0., 0.25, 0.5, 1.] {
            let p = surface.geometry().evaluate(u, v).unwrap().point;
            point_near(p, [1. + 8. * u, 2., 3. + HEIGHT * v]);
        }
    }
    projected_extent(surface.preview(), [0., 0., 1.], 3., 8.);
    assert!(!kernel_bridge::is_watertight(surface.preview()));
}

#[test]
fn closed_surface_profile_has_seam_but_remains_uncapped() {
    let (e, id) = evaluate(K::SurfaceExtrude, Profile::Rectangle, HEIGHT);
    let Value::Surface(surface) = one(&e, id) else {
        panic!("mathematical surface expected");
    };
    for v in [0., 0.5, 1.] {
        let a = surface.geometry().evaluate(0., v).unwrap().point;
        let b = surface.geometry().evaluate(1., v).unwrap().point;
        point_near(a, [-4., -3., HEIGHT * v]);
        point_near(a, b);
    }
    for u in [0., 0.125, 0.375, 0.625, 0.875, 1.] {
        let a = surface.geometry().evaluate(u, 0.).unwrap().point;
        let b = surface.geometry().evaluate(u, 1.).unwrap().point;
        near(a[2], 0.);
        point_near(b, [a[0], a[1], HEIGHT]);
        assert!((a[0].abs() - 4.).abs() <= EPS || (a[1].abs() - 3.).abs() <= EPS);
    }
    assert!(!kernel_bridge::is_watertight(surface.preview()));
}

#[test]
fn solid_nodes_refuse_open_profile_instead_of_inventing_a_cap() {
    rejected(K::Extrude, Profile::Line, HEIGHT, "閉じた断面");
    rejected(K::ExactExtrude, Profile::Line, HEIGHT, "閉じていません");
}

#[test]
fn native_prism_preserves_signed_height_and_dimensions() {
    for height in [HEIGHT, -HEIGHT] {
        let (e, id) = evaluate(K::ExactExtrude, Profile::Rectangle, height);
        let Value::Brep(body) = one(&e, id) else {
            panic!("native B-rep expected");
        };
        check_closed_prism(body, [1., 0., 0.], [0., 0., 1.], height);
    }
}

#[test]
fn tilted_profile_distinguishes_world_z_from_local_normal() {
    // Rotation about world Y by 30 degrees: local width axis and plane normal.
    let (s, c) = 30_f64.to_radians().sin_cos();
    rejected(K::Extrude, Profile::TiltedRectangle, HEIGHT, "XY 平面");

    let (e, id) = evaluate(K::SurfaceExtrude, Profile::TiltedRectangle, HEIGHT);
    let Value::Surface(surface) = one(&e, id) else {
        panic!("mathematical surface expected");
    };
    point_near(
        surface.geometry().evaluate(0., 0.).unwrap().point,
        [-4. * c, -3., 4. * s],
    );
    point_near(
        surface.geometry().evaluate(0., 1.).unwrap().point,
        [-4. * c, -3., 4. * s + HEIGHT],
    );
    assert!(!kernel_bridge::is_watertight(surface.preview()));

    for height in [HEIGHT, -HEIGHT] {
        let (e, id) = evaluate(K::ExactExtrude, Profile::TiltedRectangle, height);
        let Value::Brep(body) = one(&e, id) else {
            panic!("native B-rep expected");
        };
        check_closed_prism(body, [c, 0., -s], [s, 0., c], height);
    }
}

#[test]
fn negative_and_zero_heights_respect_each_nodes_admitted_range() {
    for kind in [K::Extrude, K::SurfaceExtrude] {
        for height in [-HEIGHT, 0.] {
            rejected(kind, Profile::Rectangle, height, "範囲");
        }
    }
    rejected(K::ExactExtrude, Profile::Rectangle, 0., "0 以外");
}
