//! B-rep surface area and centroid against closed-form values.
use nodes::kernel_bridge as kb;
use nodes::kernel_ops as ko;
use nodes::model::{NodeKind as K, Value};
use nodes::nurbs_nodes;
use std::f64::consts::PI;
use std::sync::Arc;

fn go() -> bool {
    false
}

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs().max(1e-300)
}

#[test]
fn cylinder_mass_matches_closed_forms() {
    let c = kb::cylinder([1., 2., 3.], [0., 0., 1.], 10., 20., &go).unwrap();
    let m = ko::mass_properties(&c, &go).unwrap();
    assert!(rel(m.volume, PI * 100. * 20.) < 1e-3, "{m:?}");
    assert!(
        rel(m.area, 2. * PI * 100. + 2. * PI * 10. * 20.) < 1e-3,
        "{m:?}"
    );
    assert!((m.centroid[0] - 1.).abs() < 1e-3, "{m:?}");
    assert!((m.centroid[1] - 2.).abs() < 1e-3, "{m:?}");
    assert!((m.centroid[2] - 13.).abs() < 1e-3, "{m:?}");
}

#[test]
fn sphere_mass_matches_closed_forms() {
    let s = kb::sphere([5., -4., 2.], 10., &go).unwrap();
    let m = ko::mass_properties(&s, &go).unwrap();
    assert!(rel(m.volume, 4. / 3. * PI * 1000.) < 1e-3, "{m:?}");
    assert!(rel(m.area, 4. * PI * 100.) < 1e-3, "{m:?}");
    for (c, want) in m.centroid.iter().zip([5., -4., 2.]) {
        assert!((c - want).abs() < 1e-2, "{m:?}");
    }
}

#[test]
fn box_area_and_nodes() {
    let b = Value::Brep(Arc::new(kb::box_solid(10., 20., 30., &go).unwrap()));
    let area = nurbs_nodes::run(K::ExactArea, &[&b], &go).unwrap();
    let [Value::Number(a)] = area.as_slice() else {
        panic!("expected a number")
    };
    assert!(rel(*a, 2. * (200. + 300. + 600.)) < 1e-6, "{a}");
    let centroid = nurbs_nodes::run(K::ExactCentroid, &[&b], &go).unwrap();
    assert!(matches!(centroid.as_slice(), [Value::Point(p)] if p.iter().all(|v| v.is_finite())));
}

#[test]
fn open_sheet_has_area_but_no_centroid() {
    let b = Value::Brep(Arc::new(kb::box_solid(10., 20., 30., &go).unwrap()));
    let open = nurbs_nodes::run(K::ExactRemoveFace, &[&b, &Value::Number(0.)], &go).unwrap();
    let sheet = &open[0];
    assert!(nurbs_nodes::run(K::ExactArea, &[sheet], &go).is_ok());
    assert!(nurbs_nodes::run(K::ExactCentroid, &[sheet], &go).is_err());
}

#[test]
fn nodes_are_registered_and_serialise_by_snake_case_name() {
    for (kind, name) in [
        (K::ExactArea, "exact_area"),
        (K::ExactCentroid, "exact_centroid"),
    ] {
        assert!(K::all().contains(&kind));
        assert!(nurbs_nodes::is_kind(kind));
        let text = serde_json::to_string(&kind).unwrap();
        assert_eq!(text, format!("\"{name}\""));
        assert_eq!(serde_json::from_str::<K>(&text).unwrap(), kind);
    }
    let m = ko::mass_properties(&kb::box_solid(1., 1., 1., &go).unwrap(), &|| true);
    assert!(m.is_err());
}

/// Regression tests moved from profile_local_centroid.rs.
mod profile_local_centroid {
    // A distant sketch coordinate origin must not move tiny region centroids or flip a revolve.
    use solidcraft_geom::{Loop2, Plane, Region2, Vec2, Vec3};
    use solidcraft_kernel::canonical_revolve_axis;

    fn rect(base: Vec2, w: f64, h: f64) -> Loop2 {
        Loop2::polygon(&[
            base,
            base + Vec2::new(w, 0.0),
            base + Vec2::new(w, h),
            base + Vec2::new(0.0, h),
        ])
    }

    #[test]
    fn small_rectangular_loop_centroid_is_not_a_world_scale_moment() {
        for base in [
            Vec2::ZERO,
            Vec2::new(950272.0, 950272.0),
            Vec2::new(-950272.0, -950272.0),
        ] {
            let lp = rect(base, 6.0 / 1024.0, 11.0 / 1024.0);
            let expected = base + Vec2::new(3.0 / 1024.0, 5.5 / 1024.0);
            let c = lp.centroid();
            assert!(
                c.dist(expected) < 3e-10,
                "base {base:?}: {c:?} instead of {expected:?}"
            );
            assert!(lp.reversed().centroid().dist(expected) < 3e-10);
        }
    }

    #[test]
    fn locally_small_profile_keeps_revolve_direction_after_rebasing_sketch() {
        for base in [Vec2::ZERO, Vec2::new(950272.0, 950272.0)] {
            let region = Region2 {
                outer: rect(base, 6.0 / 1024.0, 11.0 / 1024.0),
                holes: vec![],
            };
            let plane = Plane {
                origin: Vec3::new(-base.x, -base.y, 0.0),
                ..Plane::XY
            };
            let axis = canonical_revolve_axis(
                &plane,
                &region,
                base + Vec2::new(-0.125, 0.0),
                Vec2::new(0.0, 1.0),
            )
            .expect("valid outside axis");
            assert_eq!(
                axis,
                -Vec3::Y,
                "plane must send the same physical profile in +Z: base {base:?}"
            );
        }
    }

    #[test]
    fn asymmetric_void_has_the_same_weighted_center_after_translation() {
        let outer_area = 0.125 * 0.25;
        let inner_area = 0.0625 * 0.03125;
        let expected_local = (Vec2::new(0.0625, 0.125) * outer_area
            - Vec2::new(0.078125, 0.21875) * inner_area)
            / (outer_area - inner_area);
        for base in [Vec2::ZERO, Vec2::new(950272.0, -950272.0)] {
            let region = Region2 {
                outer: rect(base, 0.125, 0.25),
                holes: vec![rect(base + Vec2::new(0.046875, 0.203125), 0.0625, 0.03125).reversed()],
            };
            let c = region.centroid();
            assert!(
                c.dist(base + expected_local) < 3e-10,
                "{c:?} expected {:?}",
                base + expected_local
            );
        }
    }

    #[test]
    fn partial_revolve_stays_on_the_same_physical_side_after_rebasing() {
        let rounded = |base: Vec2| {
            let region = Region2 {
                outer: rect(base, 6.0 / 1024.0, 11.0 / 1024.0),
                holes: vec![],
            };
            let plane = Plane {
                origin: Vec3::new(-base.x, -base.y, 0.0),
                ..Plane::XY
            };
            let body = solidcraft_kernel::revolve(
                &plane,
                &[region],
                base + Vec2::new(-0.125, 0.0),
                Vec2::new(0.0, 1.0),
                0.6,
            )
            .unwrap();
            body[0].outline_bounds()
        };
        let at_origin = rounded(Vec2::ZERO);
        let rebased = rounded(Vec2::new(950_272.0, 950_272.0));
        assert!(at_origin.max.z > 0.07 && at_origin.min.z.abs() < 1e-12);
        assert!(
            rebased.min.dist(at_origin.min) < 1e-12 && rebased.max.dist(at_origin.max) < 1e-12,
            "{rebased:?} versus {at_origin:?}"
        );
    }
}
