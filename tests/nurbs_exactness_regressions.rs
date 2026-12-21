//! Exactness regressions for the exact B-rep path: watertight previews, Euler characteristic,
//! closed-form volumes within the documented tolerance, and STEP round trips.
use nodes::kernel_bridge::{self as kb, Bool, BrepValue};
use nodes::kernel_ops as ko;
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
    for size in [1., 10., 100., 1e3, 2500.] {
        let c = tol::chord(size);
        assert!(
            (tol::CHORD_MIN..=tol::CHORD_MAX).contains(&c),
            "{size}: {c}"
        );
    }
    // Larger bodies keep a fixed number of chords across their size, so their meshes stay
    // within the triangle budget.
    for size in [1e4, 1e5, 1e6] {
        assert_eq!(tol::chord(size), size * tol::CHORD_LARGE_FRACTION, "{size}");
    }
    assert_eq!(tol::chord(f64::NAN), tol::CHORD_MAX);
    assert_eq!(tol::chord(-1.), tol::CHORD_MAX);
    const { assert!(tol::ABS < tol::STITCH && tol::STITCH < tol::CLOSE) };
}

/// The index of the edge whose middle is nearest `at`.
fn edge_at(b: &BrepValue, at: [f64; 3]) -> usize {
    let d2 =
        |x: f64, y: f64, z: f64| (x - at[0]).powi(2) + (y - at[1]).powi(2) + (z - at[2]).powi(2);
    let edges = b.body().edges(kb::tol::chord(b.body().size())).unwrap();
    edges
        .iter()
        .min_by(|p, q| d2(p.mid.x, p.mid.y, p.mid.z).total_cmp(&d2(q.mid.x, q.mid.y, q.mid.z)))
        .map(|e| e.index)
        .unwrap()
}

/// A 40 x 40 x 20 block whose front wall is an arc of radius 40 (the body of the kernel's curved
/// edge tests). The edge where the arc wall meets the floor has its middle at (0, 10, 0).
fn arc_walled_block() -> BrepValue {
    let block = kb::box_solid(40., 40., 20., &go).unwrap();
    let tool = kb::cylinder([0., 50., 0.], [0., 0., 1.], 40., 20., &go).unwrap();
    kb::boolean(&block, &tool, Bool::Intersection, &go).unwrap()
}

#[test]
fn variable_fillet_on_an_arc_edge_stays_closed_and_watertight() {
    let body = arc_walled_block();
    let edge = edge_at(&body, [0., 10., 0.]);
    let r = ko::fillet_variable(&body, edge, 2., 3.4, &go).unwrap();
    assert!(r.is_closed(), "arc fillet is not closed");
    assert!(
        kb::is_watertight(r.preview()),
        "arc fillet preview is not watertight"
    );
    assert!(
        kb::boundary_edges(r.preview()).is_empty(),
        "arc fillet has open edges"
    );
    assert_eq!(euler(r.preview()), 2, "arc fillet Euler characteristic");
    // A fillet only removes material: about 1.6 mm^2 of section over the ~42 mm arc, so ~67 mm^3.
    let removed = body.volume().unwrap() - r.volume().unwrap();
    assert!(removed > 0.5 && removed < 200., "removed {removed} mm^3");
    let mesh_v = kb::mesh_volume(r.preview()).abs();
    assert!(
        rel(mesh_v, r.volume().unwrap()) < 1e-2,
        "mesh {mesh_v} vs exact"
    );
}

#[test]
fn variable_fillet_on_an_arc_edge_refuses_a_law_it_cannot_fit_in_japanese() {
    let body = arc_walled_block();
    let edge = edge_at(&body, [0., 10., 0.]);
    // The kernel's own limit for this edge: 2 -> 4 cannot be built. Since the
    // radius law is extended past the edge ends with its exact end slope (#2115),
    // the refusal may come from the fit or from the extended blend overrunning
    // the neighbouring faces; either way the advice is to soften the law.
    let e = ko::fillet_variable(&body, edge, 2., 4., &go).unwrap_err();
    assert!(e.starts_with("可変フィレット"), "{e}");
    assert!(
        e.contains("許容差") || e.contains("両側の面に収まりません"),
        "{e}"
    );
    assert!(e.contains("両端の半径の差を小さく"), "{e}");
}

#[test]
fn variable_fillet_rejects_a_non_positive_radius_without_panicking() {
    let body = arc_walled_block();
    let edge = edge_at(&body, [0., 10., 0.]);
    for (r0, r1) in [(0., 2.), (2., -1.), (f64::NAN, 2.)] {
        let e = ko::fillet_variable(&body, edge, r0, r1, &go).unwrap_err();
        assert!(e.contains("半径"), "{r0}, {r1}: {e}");
    }
}

#[test]
fn variable_fillet_on_a_straight_edge_is_closed_and_watertight() {
    let body = kb::box_solid(40., 30., 20., &go).unwrap();
    // The top edge at the back of the box (x runs along it, y = 15, z = 20).
    let edge = edge_at(&body, [0., 15., 20.]);
    let r = ko::fillet_variable(&body, edge, 2., 5., &go).unwrap();
    assert!(r.is_closed(), "straight fillet is not closed");
    assert!(
        kb::is_watertight(r.preview()),
        "straight fillet preview is not watertight"
    );
    assert_eq!(
        euler(r.preview()),
        2,
        "straight fillet Euler characteristic"
    );
    assert!(r.volume().unwrap() < body.volume().unwrap());
}

#[test]
fn variable_fillet_on_a_nurbs_edge_is_closed_or_refused_in_japanese() {
    // A cylinder meets a sphere off its centre: the edge where they meet is a space curve that is
    // not a circle, so the kernel carries it as a NURBS curve.
    let cylinder = kb::cylinder([0., 0., -30.], [0., 0., 1.], 10., 60., &go).unwrap();
    let sphere = kb::sphere([6., 0., 0.], 20., &go).unwrap();
    let body = kb::boolean(&cylinder, &sphere, Bool::Union, &go).unwrap();
    // (-10, 0, 12) lies on the cylinder wall and on the sphere.
    let edge = edge_at(&body, [-10., 0., 12.]);
    match ko::fillet_variable(&body, edge, 1., 2., &go) {
        Ok(r) => {
            assert!(r.is_closed(), "NURBS-edge fillet is not closed");
            assert!(
                kb::is_watertight(r.preview()),
                "NURBS-edge fillet preview is not watertight"
            );
            assert_eq!(
                euler(r.preview()),
                2,
                "NURBS-edge fillet Euler characteristic"
            );
        }
        Err(e) => assert!(e.starts_with("可変フィレット") && e.contains("。"), "{e}"),
    }
}

/// Regression tests moved from thicken_thin_sharp.rs.
mod thicken_thin_sharp {
    // Thin Thicken must not weld the two distinct offsets of a sharp edge.
    use solidcraft_geom::{Loop2, Plane, Region2, Vec2, Vec3};
    use solidcraft_kernel::{
        Body, box_solid, measure, patch_region, remove_faces, stitch, thicken,
    };

    fn corner(length: f64) -> Body {
        let b = box_solid(Vec3::ZERO, Vec3::new(10.0, length, 10.0)).unwrap();
        let remove: Vec<_> = (0..b.face_count())
            .filter(|&i| {
                b.planar_face(i)
                    .is_some_and(|p| p.normal().x < 0.99 && p.normal().z < 0.99)
            })
            .collect();
        let sheet = remove_faces(&b, &remove).unwrap();
        assert!(sheet.is_surface());
        assert_eq!(sheet.face_count(), 2);
        sheet
    }

    #[test]
    fn thin_outward_corner_keeps_its_two_slabs_and_wedge() {
        let t: f64 = 0.01;
        for length in [100.0, 1_000.0, 10_000.0] {
            let solid = thicken(&corner(length), t, false).unwrap();
            assert!(!solid.is_surface());
            assert_eq!(
                solid.face_count(),
                13,
                "missing sharp-edge walls at length {length}"
            );
            let expected = 2.0 * 10.0 * length * t + 0.5 * t * t * length;
            let volume = measure(&solid).unwrap().volume;
            assert!(
                (volume - expected).abs() < 1e-7,
                "{volume}, expected {expected}"
            );
        }
    }

    #[test]
    fn thin_inside_corner_is_still_refused() {
        let sheet = corner(1_000.0);
        for (thickness, symmetric) in [(-0.01, false), (0.02, true)] {
            match thicken(&sheet, thickness, symmetric) {
                Err(e) => assert!(e.to_string().contains("inside corner"), "{e}"),
                Ok(b) => panic!("accepted an inside corner with {} faces", b.face_count()),
            }
        }
    }

    #[test]
    fn thin_coplanar_seam_still_stays_shared() {
        fn panel(left: f64, right: f64) -> Body {
            let outer = Loop2::polygon(&[
                Vec2::new(left, 0.0),
                Vec2::new(right, 0.0),
                Vec2::new(right, 1_000.0),
                Vec2::new(left, 1_000.0),
            ]);
            patch_region(
                &Plane::XY,
                &Region2 {
                    outer,
                    holes: vec![],
                },
            )
            .unwrap()
        }
        let b = stitch(&[&panel(0.0, 10.0), &panel(10.0, 20.0)], 1e-6).unwrap();
        let out = thicken(&b, 0.01, true).unwrap();
        assert_eq!(out.face_count(), 10, "no wall along the smooth seam");
        assert!((measure(&out).unwrap().volume - 200.0).abs() < 1e-7);
    }
}

/// Regression tests moved from untrim_straight_hole_pick.rs.
mod untrim_straight_hole_pick {
    // Picking an exact point along a slot must not fill the neighboring hole.
    use solidcraft_geom::{Loop2, Plane, Region2, Vec2, Vec3};
    use solidcraft_kernel::{UntrimHoles, measure, patch_region, untrim};

    fn rectangle(left: f64, bottom: f64, right: f64, top: f64) -> Loop2 {
        Loop2::polygon(&[
            Vec2::new(left, bottom),
            Vec2::new(right, bottom),
            Vec2::new(right, top),
            Vec2::new(left, top),
        ])
    }

    fn fixture(circle_center: Vec2) -> solidcraft_kernel::Body {
        let region = Region2 {
            outer: rectangle(0.0, 0.0, 300.0, 100.0),
            holes: vec![
                rectangle(20.0, 20.0, 276.0, 40.0).reversed(),
                Loop2::circle(circle_center, 1.0).reversed(),
            ],
        };
        patch_region(&Plane::XY, &region).expect("real face with a long slot and a circular hole")
    }

    #[test]
    fn a_pick_on_the_long_slot_keeps_the_small_circle() {
        let b = fixture(Vec2::new(24.0, 42.25));
        let out = untrim(
            &b,
            0,
            UntrimHoles::At(&[Vec3::new(24.0, 40.0, 0.0)]),
            false,
            false,
        )
        .unwrap();
        let area = measure(&out).unwrap().area;
        let want = 30_000.0 - std::f64::consts::PI;
        assert!(
            (area - want).abs() < 0.01,
            "restored the wrong opening: {area} vs {want}"
        );
    }

    #[test]
    fn a_pick_on_the_small_circle_keeps_the_long_slot() {
        let b = fixture(Vec2::new(24.0, 42.25));
        let out = untrim(
            &b,
            0,
            UntrimHoles::At(&[Vec3::new(24.0, 43.25, 0.0)]),
            false,
            false,
        )
        .unwrap();
        let area = measure(&out).unwrap().area;
        assert!(
            (area - 24_880.0).abs() < 1e-6,
            "restored the wrong opening: {area}"
        );
    }

    #[test]
    fn a_line_extension_does_not_count_as_its_hole_boundary() {
        let b = fixture(Vec2::new(16.0, 40.25));
        let out = untrim(
            &b,
            0,
            UntrimHoles::At(&[Vec3::new(15.0, 40.0, 0.0)]),
            false,
            false,
        )
        .unwrap();
        let area = measure(&out).unwrap().area;
        assert!(
            (area - 24_880.0).abs() < 1e-6,
            "extended the slot edge past its endpoint: {area}"
        );
    }
}

/// Regression tests moved from solid_offset_thin_wall.rs.
mod solid_offset_thin_wall {
    // A solid face offset must not move an intact thin sheet through its opposite wall.
    use solidcraft_geom::Vec3;
    use solidcraft_kernel::{Body, box_solid, measure, offset_solid_faces};

    fn plate(x: f64, y: f64, thickness: f64) -> (Body, usize) {
        let plate = box_solid(Vec3::ZERO, Vec3::new(x, y, thickness)).unwrap();
        let top = (0..plate.face_count())
            .find(|i| {
                plate
                    .face_plane(*i)
                    .is_some_and(|p| p.normal().z > 0.99 && p.origin.z > 0.99 * thickness)
            })
            .unwrap();
        (plate, top)
    }

    #[test]
    fn a_thin_planar_wall_cannot_be_offset_through_its_opposite_face() {
        for (x, y, t) in [(10.0, 10.0, 10.0), (10.0, 10_000.0, 0.005)] {
            let (b, face) = plate(x, y, t);
            match offset_solid_faces(&b, Some(&[face]), -2.0 * t) {
                Ok(b) => panic!(
                    "accepted an inside-out solid: volume {:?}",
                    measure(&b).ok().map(|m| m.volume)
                ),
                Err(e) => assert!(e.to_string().contains("faces would cross"), "{e}"),
            }
            assert!(
                offset_solid_faces(&b, Some(&[face]), -t).is_err(),
                "exactly collapsed wall"
            );
        }
    }

    #[test]
    fn a_thin_planar_wall_accepts_valid_moves_on_both_sides() {
        let (b, top) = plate(10.0, 10_000.0, 0.005);
        for (d, expected) in [(-0.0025, 250.0), (0.0025, 750.0)] {
            let out = offset_solid_faces(&b, Some(&[top]), d).unwrap();
            let measured = measure(&out).unwrap().volume;
            assert!(
                (measured - expected).abs() < 1e-8,
                "got {measured} instead of {expected}"
            );
        }
    }
}
