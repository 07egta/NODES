//! Exactness regressions for the exact B-rep path: watertight previews, Euler characteristic,
//! closed-form volumes within the documented tolerance, and STEP round trips.
use nodes::kernel_bridge::{self as kb, Bool, BrepValue};
use nodes::model::Mesh;
use std::collections::HashSet;
use std::f64::consts::PI;

fn go() -> bool {
    false
}

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs().max(1e-300)
}

/// V - E + F of a triangle mesh, counting vertices that some triangle uses.
fn euler(m: &Mesh) -> i64 {
    let mut vertices = HashSet::new();
    let mut edges = HashSet::new();
    for t in &m.triangles {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            vertices.insert(a);
            edges.insert((a.min(b), a.max(b)));
        }
    }
    vertices.len() as i64 - edges.len() as i64 + m.triangles.len() as i64
}

fn shapes() -> Vec<(&'static str, BrepValue, f64, i64)> {
    let r = 10.;
    let box3 = kb::box_solid(40., 30., 20., &go).unwrap();
    let cylinder = kb::cylinder([0.; 3], [0., 0., 1.], r, 20., &go).unwrap();
    let sphere = kb::sphere([1., 2., 3.], r, &go).unwrap();
    let torus = kb::torus(20., 5., &go).unwrap();
    let rounded = kb::fillet(&box3, 3., &[], &go).unwrap();
    // (name, body, closed-form volume or NaN when only a bound is known, Euler characteristic)
    vec![
        ("box", box3, 40. * 30. * 20., 2),
        ("cylinder", cylinder, PI * r * r * 20., 2),
        ("sphere", sphere, 4. / 3. * PI * r * r * r, 2),
        ("torus", torus, 2. * PI * PI * 20. * 25., 0),
        ("rounded box", rounded, f64::NAN, 2),
    ]
}

#[test]
fn previews_are_watertight_with_the_right_euler_characteristic() {
    for (name, body, _, chi) in shapes() {
        assert!(body.is_closed(), "{name} is not closed");
        assert!(
            kb::is_watertight(body.preview()),
            "{name} preview is not watertight"
        );
        assert!(body.mesh_is_watertight(), "{name}");
        assert!(
            kb::boundary_edges(body.preview()).is_empty(),
            "{name} has open edges"
        );
        assert_eq!(euler(body.preview()), chi, "{name} Euler characteristic");
    }
}

#[test]
fn volumes_match_closed_forms_within_tolerance() {
    for (name, body, expected, _) in shapes() {
        let v = body.volume().unwrap();
        if expected.is_nan() {
            assert!(
                v < 40. * 30. * 20. && v > 40. * 30. * 20. * 0.9,
                "{name} {v}"
            );
        } else {
            assert!(rel(v, expected) < 1e-3, "{name}: {v} vs {expected}");
        }
        // The preview mesh volume agrees with the exact measure within the chord error.
        let mesh_v = kb::mesh_volume(body.preview()).abs();
        assert!(rel(mesh_v, v) < 5e-3, "{name}: mesh {mesh_v} vs {v}");
    }
}

#[test]
fn boolean_results_stay_closed_and_bounded() {
    let a = kb::cylinder([0., 0., -30.], [0., 0., 1.], 10., 60., &go).unwrap();
    let b = kb::cylinder([-30., 0., 0.], [1., 0., 0.], 10., 60., &go).unwrap();
    let (va, vb) = (a.volume().unwrap(), b.volume().unwrap());
    let union = kb::boolean(&a, &b, Bool::Union, &go).unwrap();
    let inter = kb::boolean(&a, &b, Bool::Intersection, &go).unwrap();
    let diff = kb::boolean(&a, &b, Bool::Difference, &go).unwrap();
    for (name, s) in [
        ("union", &union),
        ("intersection", &inter),
        ("difference", &diff),
    ] {
        assert!(s.is_closed(), "{name}");
        assert!(kb::is_watertight(s.preview()), "{name} preview");
    }
    let (vu, vi, vd) = (
        union.volume().unwrap(),
        inter.volume().unwrap(),
        diff.volume().unwrap(),
    );
    // Inclusion-exclusion: |A u B| = |A| + |B| - |A n B| and |A - B| = |A| - |A n B|.
    assert!(rel(vu, va + vb - vi) < 2e-3, "{vu} vs {}", va + vb - vi);
    assert!(rel(vd, va - vi) < 2e-3, "{vd} vs {}", va - vi);
}

#[test]
fn step_round_trip_keeps_closure_and_volume() {
    for (name, body, _, _) in shapes() {
        let text = kb::step_export(&[&body], &go).unwrap();
        let back = kb::step_import(&text, &go).unwrap();
        assert_eq!(back.len(), 1, "{name}");
        let b = &back[0];
        assert!(b.is_closed(), "{name} reopened open");
        assert!(kb::is_watertight(b.preview()), "{name} reimport preview");
        let (v0, v1) = (body.volume().unwrap(), b.volume().unwrap());
        assert!(rel(v1, v0) < 1e-4, "{name}: {v1} vs {v0}");
    }
}

#[test]
fn display_tolerance_follows_the_one_policy() {
    use kb::tol;
    for size in [1., 10., 100., 1e4] {
        let c = tol::chord(size);
        assert!(
            (tol::CHORD_MIN..=tol::CHORD_MAX).contains(&c),
            "{size}: {c}"
        );
    }
    assert_eq!(tol::chord(f64::NAN), tol::CHORD_MAX);
    assert_eq!(tol::chord(-1.), tol::CHORD_MAX);
    const { assert!(tol::ABS < tol::STITCH && tol::STITCH < tol::CLOSE) };
}
