//! Exercise the exact private production witness in the root-package CI suite.
mod empty_cut {
    include!("../crates/sc-kernel/src/boolean_guard/empty_cut.rs");
}
mod near {
    include!("../crates/sc-kernel/src/boolean_guard/near.rs");
}

use solidcraft_geom::Vec3;
use solidcraft_kernel::{box_solid, cylinder};

#[test]
fn empty_cut_witness_rejects_a_surviving_corner_but_not_complete_coverage() {
    let target = box_solid(Vec3::ZERO, Vec3::new(10., 10., 10.)).unwrap();
    let round = cylinder(Vec3::new(5., 5., -5.), Vec3::Z, 4.99, 20.).unwrap();
    let full = box_solid(Vec3::new(-1., -1., -1.), Vec3::new(11., 11., 11.)).unwrap();
    let chord = 0.025;
    let tol = 2. * chord;
    let ma = target.tessellate(chord).unwrap();
    let mut mb = round.tessellate(chord).unwrap();
    let (aa, bb) = (ma.bounds(), mb.bounds());
    for (a, b) in [
        (aa.min.x, bb.min.x),
        (aa.min.y, bb.min.y),
        (aa.min.z, bb.min.z),
    ] {
        assert!(a >= b - tol);
    }
    for (a, b) in [
        (aa.max.x, bb.max.x),
        (aa.max.y, bb.max.y),
        (aa.max.z, bb.max.z),
    ] {
        assert!(a <= b + tol);
    }
    assert!(empty_cut::uncovered_target(
        &ma,
        &mb,
        round.face_count(),
        tol,
        20_000
    ));
    assert!(!empty_cut::uncovered_target(
        &ma,
        &ma,
        target.face_count(),
        tol,
        20_000
    ));
    let full_mesh = full.tessellate(chord).unwrap();
    assert!(!empty_cut::uncovered_target(
        &ma,
        &full_mesh,
        full.face_count(),
        tol,
        20_000
    ));
    // Simulate incomplete face metadata: bounds still contain the target, but the
    // sampled rejection must not trust a tool triangulation with omitted faces.
    mb.tri_face.fill(0);
    assert!(!empty_cut::uncovered_target(
        &ma,
        &mb,
        round.face_count(),
        tol,
        20_000
    ));
}
