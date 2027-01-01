//! Regression for #2422 through the real entry point: mirroring a ring across a plane it is
//! symmetric about with "keep the original" joins the copy to the original. Before the strict
//! coincidence check the union of the two coincided surfaces ran for minutes without finishing.

use nodes::kernel_bridge as kb;
use nodes::kernel_ops;
use solidcraft_geom::Vec3;
use solidcraft_kernel as sk;

#[test]
fn mirroring_a_ring_with_keep_joins_it_with_its_mirror_image() {
    let stop = || false;
    let ring = sk::torus(Vec3::ZERO, 30.0, 8.0).unwrap();
    let value = kb::BrepValue::new(ring, &stop).unwrap();
    let bodies = kernel_ops::mirror(&value, 0, true, &stop).expect("mirror with keep");
    assert_eq!(
        bodies.len(),
        1,
        "the ring and its mirror image are one solid"
    );
    let body = bodies[0].body();
    assert_eq!(body.shell_count(), 1);
    assert!(body.validity().is_empty(), "{:?}", body.validity());
    assert!(bodies[0].native_is_closed());
    assert!(bodies[0].is_closed());
    assert!(
        body.history().is_some_and(|h| h.operands == 2),
        "the union records both operands"
    );
    let tol = (body.size() * 1e-5).max(1e-6);
    let volume = body.tessellate_with(tol, true).unwrap().measure().volume;
    let expected = 2.0 * std::f64::consts::PI * std::f64::consts::PI * 30.0 * 8.0 * 8.0;
    assert!(
        (volume - expected).abs() < 1e-3 * expected,
        "{volume} vs {expected}"
    );
}
