//! Regression fixtures for the existing solid Revolve node and bridge.
//! Millimetres and degrees at the NODES boundary; analytic sector volumes.
//! Do not assume one B-rep face per analytic surface: periodic faces may be split.
use nodes::kernel_bridge::{self as kb, BrepValue};
use nodes::model::{Curve, NodeKind, Value};
use nodes::nurbs_nodes;
use solidcraft_geom::Vec3;
use std::f64::consts::{FRAC_PI_2, TAU};
use std::sync::Arc;

const OUTER: f64 = 5.0;
const HEIGHT: f64 = 4.0;
// The display mesh is chord-tolerance limited, not an exact circle.
const DIM_TOL: f64 = 0.1;
const VOL_REL_TOL: f64 = 0.005;

fn xyz(p: Vec3) -> [f64; 3] {
    [p.x, p.y, p.z]
}

fn rect(origin: Vec3, radial: Vec3, axis: Vec3, inner: f64, closed: bool) -> Curve {
    let points = [(inner, 0.0), (OUTER, 0.0), (OUTER, HEIGHT), (inner, HEIGHT)]
        .map(|(r, z)| xyz(origin + radial * r + axis * z));
    Curve {
        points: points.to_vec(),
        closed,
        geometry: None,
    }
}

fn near(actual: f64, expected: f64, tol: f64, label: &str) {
    assert!(
        actual.is_finite() && (actual - expected).abs() <= tol,
        "{label}: actual {actual}, expected {expected}, tolerance {tol}"
    );
}

/// Distance from the axis (the origin of the radial plane) to a triangle projected on it.
fn axis_distance(t: [[f64; 2]; 3]) -> f64 {
    let cross = |a: [f64; 2], b: [f64; 2]| a[0] * b[1] - a[1] * b[0];
    let side: Vec<f64> = (0..3)
        .map(|i| {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            cross([b[0] - a[0], b[1] - a[1]], [-a[0], -a[1]])
        })
        .collect();
    // Faces in planes through the axis project to segments: only their edges count.
    let area = cross(
        [t[1][0] - t[0][0], t[1][1] - t[0][1]],
        [t[2][0] - t[0][0], t[2][1] - t[0][1]],
    );
    let scale = t
        .iter()
        .flatten()
        .fold(0.0_f64, |m, v| m.max(v.abs()))
        .max(1.0);
    let flat = area.abs() <= 1e-9 * scale * scale;
    if !flat && (side.iter().all(|s| *s >= 0.0) || side.iter().all(|s| *s <= 0.0)) {
        return 0.0;
    }
    (0..3)
        .map(|i| {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            let e = [b[0] - a[0], b[1] - a[1]];
            let len2 = e[0] * e[0] + e[1] * e[1];
            let s = if len2 > 0.0 {
                (-(a[0] * e[0] + a[1] * e[1]) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (a[0] + s * e[0]).hypot(a[1] + s * e[1])
        })
        .fold(f64::INFINITY, f64::min)
}

fn check_body(body: &BrepValue, origin: Vec3, radial: Vec3, axis: Vec3, inner: f64, angle: f64) {
    assert!(body.native_is_closed(), "native B-rep is not closed");
    assert!(body.mesh_is_watertight(), "preview seam is not watertight");
    assert!(body.is_closed());
    assert_eq!(body.body().shell_count(), 1);
    assert!(!body.body().is_mesh());
    assert!(body.face_count() > 0);
    assert!(body.edge_count() > 0);

    let expected_volume = 0.5 * angle * HEIGHT * (OUTER * OUTER - inner * inner);
    near(
        body.volume().expect("solid volume"),
        expected_volume,
        VOL_REL_TOL * expected_volume,
        "sector volume",
    );

    // Measure in an axis-aligned local frame, including when the world axis
    // is tilted and translated. No world AABB or control hull approximation.
    let azimuth = axis.cross(radial);
    let mut lo = [f64::INFINITY; 4];
    let mut hi = [f64::NEG_INFINITY; 4];
    let mesh = body.preview();
    assert!(!mesh.vertices.is_empty());
    for p in &mesh.vertices {
        let d = Vec3::new(p[0], p[1], p[2]) - origin;
        let u = d.dot(radial);
        let v = d.dot(azimuth);
        let values = [u, v, d.dot(axis), u.hypot(v)];
        for (i, value) in values.into_iter().enumerate() {
            assert!(value.is_finite());
            lo[i] = lo[i].min(value);
            hi[i] = hi[i].max(value);
        }
    }
    // The inner radius is how close the display surface comes to the axis. Measure it on
    // the triangles, not the vertices: a full disc cap may be triangulated from its rim
    // alone, with no vertex on the axis even though its triangles cover it.
    let local = |i: u32| {
        let p = mesh.vertices[i as usize];
        let d = Vec3::new(p[0], p[1], p[2]) - origin;
        [d.dot(radial), d.dot(azimuth)]
    };
    let inner_reach = mesh
        .triangles
        .iter()
        .map(|t| axis_distance(t.map(local)))
        .fold(f64::INFINITY, f64::min);
    near(lo[2], 0.0, DIM_TOL, "axial start");
    near(hi[2], HEIGHT, DIM_TOL, "axial end");
    near(inner_reach, inner, DIM_TOL, "inner radius");
    near(hi[3], OUTER, DIM_TOL, "outer radius");

    if angle == TAU {
        near(lo[0], -OUTER, DIM_TOL, "full radial min");
        near(hi[0], OUTER, DIM_TOL, "full radial max");
        near(lo[1], -OUTER, DIM_TOL, "full azimuth min");
        near(hi[1], OUTER, DIM_TOL, "full azimuth max");
    } else {
        // Legacy bridge chooses the side from its fitted profile plane.
        // Require a single quarter-sector, not a specific world-side sign.
        near(lo[0], 0.0, DIM_TOL, "quarter radial min");
        near(hi[0], OUTER, DIM_TOL, "quarter radial max");
        if hi[1] > -lo[1] {
            near(lo[1], 0.0, DIM_TOL, "positive sector start");
            near(hi[1], OUTER, DIM_TOL, "positive sector end");
        } else {
            near(hi[1], 0.0, DIM_TOL, "negative sector start");
            near(lo[1], -OUTER, DIM_TOL, "negative sector end");
        }
    }

    // A partial sweep must have two radial closure faces; a full sweep
    // must have none. Sum their area rather than assume a face-count
    // invariant across native patch splitting/healing.
    let faces = body.body().faces(0.01).expect("native face measurements");
    let cap_area: f64 = faces
        .iter()
        .filter(|f| f.plane_normal.is_some_and(|n| n.dot(axis).abs() < 1e-6))
        .map(|f| f.area)
        .sum();
    let expected_cap_area = if angle == TAU {
        0.0
    } else {
        2.0 * (OUTER - inner) * HEIGHT
    };
    near(
        cap_area,
        expected_cap_area,
        0.05,
        "radial closure-face area",
    );
}

#[test]
fn exact_revolve_node_quarter_and_full_annular_sector() {
    let profile = Value::Curve(Arc::new(rect(Vec3::ZERO, Vec3::X, Vec3::Z, 2.0, true)));
    for (degrees, radians) in [(90.0, FRAC_PI_2), (360.0, TAU)] {
        let angle = Value::Number(degrees);
        let values = nurbs_nodes::run(NodeKind::ExactRevolve, &[&profile, &angle], &|| false)
            .expect("existing Revolve node");
        let [Value::Brep(body)] = values.as_slice() else {
            panic!("Revolve must return a single B-rep");
        };
        check_body(body, Vec3::ZERO, Vec3::X, Vec3::Z, 2.0, radians);
    }
}

#[test]
fn bridge_revolve_translated_oblique_axis() {
    let origin = Vec3::new(11.0, -7.0, 3.0);
    let radial = Vec3::new(0.6, -0.8, 0.0);
    let axis = Vec3::new(0.48, 0.36, 0.8);
    let profile = rect(origin, radial, axis, 2.0, true);
    for (degrees, radians) in [(90.0, FRAC_PI_2), (360.0, TAU)] {
        let body = kb::revolve(&profile, xyz(origin), xyz(axis), degrees, &|| false)
            .expect("coplanar oblique axis");
        check_body(&body, origin, radial, axis, 2.0, radians);
    }
}

#[test]
fn bridge_revolve_open_profile_closed_along_axis() {
    // Both end points are on the axis. This is a supported intersection
    // with the axis, distinct from a profile that straddles it.
    let profile = rect(Vec3::ZERO, Vec3::X, Vec3::Z, 0.0, false);
    for (degrees, radians) in [(90.0, FRAC_PI_2), (360.0, TAU)] {
        let body = kb::revolve(&profile, [0.0; 3], [0.0, 0.0, 1.0], degrees, &|| false)
            .expect("axis-contact profile");
        check_body(&body, Vec3::ZERO, Vec3::X, Vec3::Z, 0.0, radians);
    }
}

#[test]
fn bridge_revolve_rejects_profiles_crossing_the_axis() {
    let profile = rect(Vec3::ZERO, Vec3::X, Vec3::Z, -1.0, true);
    for degrees in [90.0, 360.0] {
        let error = kb::revolve(&profile, [0.0; 3], [0.0, 0.0, 1.0], degrees, &|| false)
            .expect_err("straddling the axis must not create a successful solid");
        assert!(
            error.contains("the profile crosses the revolve axis"),
            "unexpected rejection: {error}"
        );
    }
}
