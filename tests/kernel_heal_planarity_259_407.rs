//! Independent public-kernel regression for #259 and #407.
//! A shallow conical cap must never be relabelled as a Plane during whole-revolve healing.
use solidcraft_geom::{Loop2, Plane, Region2, Vec2, Vec3};
use solidcraft_kernel::boolean_checked::has_closed_native_shells;
use solidcraft_kernel::{Body, measure_volume, revolve_whole};
use std::f64::consts::TAU;

fn ring(scale: f64, rise: f64) -> Body {
    let region = Region2 {
        outer: Loop2::polygon(&[
            Vec2::new(100.0 * scale, 0.0),
            Vec2::new(200.0 * scale, 0.0),
            Vec2::new(200.0 * scale, 50.0 * scale + rise),
            Vec2::new(100.0 * scale, 50.0 * scale),
        ]),
        holes: vec![],
    };
    // Plane::XZ uses -Z as its sketch y axis, so heights above the sketch origin
    // are world -Z. Flip it to make this fixture's top land above z = 0.
    revolve_whole(
        &Plane {
            y: Vec3::Z,
            ..Plane::XZ
        },
        &[region],
        Vec2::ZERO,
        Vec2::Y,
        TAU,
    )
    .expect("native ring")
    .pop()
    .expect("one ring")
}

#[test]
fn shallow_revolution_is_not_promoted_to_exact_plane() {
    for scale in [1.0, 10.0] {
        let rise = scale * 2e-5;
        let curved = ring(scale, rise);
        let flat = ring(scale, 0.0);
        // Native plane type, not a sampled normal or the display mesh.
        let has_top_plane = |body: &Body| {
            (0..body.face_count())
                .filter_map(|i| body.planar_face(i))
                .any(|plane| plane.origin.z > 25.0 * scale)
        };
        assert!(
            has_top_plane(&flat),
            "truly planar annulus at scale {scale}"
        );
        assert!(
            !has_top_plane(&curved),
            "nonzero conical rise at scale {scale} was flattened"
        );
        // Integral of 2*pi*r*(h + rise*(r-r0)/(r1-r0)) dr.
        let r0 = 100.0 * scale;
        let r1 = 200.0 * scale;
        let h = 50.0 * scale;
        let width = r1 - r0;
        let extra = rise * (r0 * width / 2.0 + width * width / 3.0);
        let want = TAU * (h * (r1 * r1 - r0 * r0) / 2.0 + extra);
        let volume = measure_volume(&curved).expect("enclosed volume");
        // This is a legacy numerical volume check, not an exactness certificate.
        assert!((volume - want).abs() < 1e-3 * want, "{volume} vs {want}");
        // Necessary native topological closure, not a display-mesh or Euler certificate.
        assert!(has_closed_native_shells(&curved));
        assert!(has_closed_native_shells(&flat));
        assert_eq!(curved.shell_count(), 1);
    }
}
