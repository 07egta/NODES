//! A distant sketch coordinate origin must not move tiny region centroids or flip a revolve.
use solidcraft_geom::{Loop2, Plane, Region2, Vec2, Vec3};
use solidcraft_kernel::canonical_revolve_axis;

fn rect(base: Vec2, w: f64, h: f64) -> Loop2 {
    Loop2::polygon(&[base, base + Vec2::new(w, 0.0), base + Vec2::new(w, h), base + Vec2::new(0.0, h)])
}

#[test]
fn small_rectangular_loop_centroid_is_not_a_world_scale_moment() {
    for base in [Vec2::ZERO, Vec2::new(950272.0, 950272.0), Vec2::new(-950272.0, -950272.0)] {
        let lp = rect(base, 6.0 / 1024.0, 11.0 / 1024.0);
        let expected = base + Vec2::new(3.0 / 1024.0, 5.5 / 1024.0);
        let c = lp.centroid();
        assert!(c.dist(expected) < 3e-10, "base {base:?}: {c:?} instead of {expected:?}");
        assert!(lp.reversed().centroid().dist(expected) < 3e-10);
    }
}

#[test]
fn locally_small_profile_keeps_revolve_direction_after_rebasing_sketch() {
    for base in [Vec2::ZERO, Vec2::new(950272.0, 950272.0)] {
        let region = Region2 { outer: rect(base, 6.0 / 1024.0, 11.0 / 1024.0), holes: vec![] };
        let plane = Plane { origin: Vec3::new(-base.x, -base.y, 0.0), ..Plane::XY };
        let axis = canonical_revolve_axis(&plane, &region, base + Vec2::new(-0.125, 0.0), Vec2::new(0.0, 1.0)).expect("valid outside axis");
        assert_eq!(axis, -Vec3::Y, "plane must send the same physical profile in +Z: base {base:?}");
    }
}

#[test]
fn asymmetric_void_has_the_same_weighted_center_after_translation() {
    let outer_area = 0.125 * 0.25;
    let inner_area = 0.0625 * 0.03125;
    let expected_local = (Vec2::new(0.0625, 0.125) * outer_area - Vec2::new(0.078125, 0.21875) * inner_area) / (outer_area - inner_area);
    for base in [Vec2::ZERO, Vec2::new(950272.0, -950272.0)] {
        let region = Region2 { outer: rect(base, 0.125, 0.25), holes: vec![rect(base + Vec2::new(0.046875, 0.203125), 0.0625, 0.03125).reversed()] };
        let c = region.centroid();
        assert!(c.dist(base + expected_local) < 3e-10, "{c:?} expected {:?}", base + expected_local);
    }
}

#[test]
fn partial_revolve_stays_on_the_same_physical_side_after_rebasing() {
    let rounded = |base: Vec2| {
        let region = Region2 { outer: rect(base, 6.0 / 1024.0, 11.0 / 1024.0), holes: vec![] };
        let plane = Plane { origin: Vec3::new(-base.x, -base.y, 0.0), ..Plane::XY };
        let body = solidcraft_kernel::revolve(&plane, &[region], base + Vec2::new(-0.125, 0.0), Vec2::new(0.0, 1.0), 0.6).unwrap();
        body[0].outline_bounds()
    };
    let at_origin = rounded(Vec2::ZERO);
    let rebased = rounded(Vec2::new(950_272.0, 950_272.0));
    assert!(at_origin.max.z > 0.07 && at_origin.min.z.abs() < 1e-12);
    assert!(rebased.min.dist(at_origin.min) < 1e-12 && rebased.max.dist(at_origin.max) < 1e-12, "{rebased:?} versus {at_origin:?}");
}
