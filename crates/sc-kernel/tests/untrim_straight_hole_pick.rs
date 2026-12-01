//! Picking an exact point along a slot must not fill the neighboring hole.
use solidcraft_geom::{Loop2, Plane, Region2, Vec2, Vec3};
use solidcraft_kernel::{UntrimHoles, measure, patch_region, untrim};

fn rectangle(left: f64, bottom: f64, right: f64, top: f64) -> Loop2 {
    Loop2::polygon(&[Vec2::new(left, bottom), Vec2::new(right, bottom), Vec2::new(right, top), Vec2::new(left, top)])
}

fn fixture(circle_center: Vec2) -> solidcraft_kernel::Body {
    let region = Region2 {
        outer: rectangle(0.0, 0.0, 300.0, 100.0),
        holes: vec![rectangle(20.0, 20.0, 276.0, 40.0).reversed(), Loop2::circle(circle_center, 1.0).reversed()],
    };
    patch_region(&Plane::XY, &region).expect("real face with a long slot and a circular hole")
}

#[test]
fn a_pick_on_the_long_slot_keeps_the_small_circle() {
    let b = fixture(Vec2::new(24.0, 42.25));
    let out = untrim(&b, 0, UntrimHoles::At(&[Vec3::new(24.0, 40.0, 0.0)]), false, false).unwrap();
    let area = measure(&out).unwrap().area;
    let want = 30_000.0 - std::f64::consts::PI;
    assert!((area - want).abs() < 0.01, "restored the wrong opening: {area} vs {want}");
}

#[test]
fn a_pick_on_the_small_circle_keeps_the_long_slot() {
    let b = fixture(Vec2::new(24.0, 42.25));
    let out = untrim(&b, 0, UntrimHoles::At(&[Vec3::new(24.0, 43.25, 0.0)]), false, false).unwrap();
    let area = measure(&out).unwrap().area;
    assert!((area - 24_880.0).abs() < 1e-6, "restored the wrong opening: {area}");
}

#[test]
fn a_line_extension_does_not_count_as_its_hole_boundary() {
    let b = fixture(Vec2::new(16.0, 40.25));
    let out = untrim(&b, 0, UntrimHoles::At(&[Vec3::new(15.0, 40.0, 0.0)]), false, false).unwrap();
    let area = measure(&out).unwrap().area;
    assert!((area - 24_880.0).abs() < 1e-6, "extended the slot edge past its endpoint: {area}");
}
