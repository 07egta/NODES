use solidcraft_geom::Vec3;
use solidcraft_kernel::{
    Body, BoolOp, boolean, cylinder, decode_native_body, encode_native_body, measure_mass,
    measure_volume, mesh_body, transform,
};

fn reopen(body: &Body) -> Body {
    decode_native_body(&encode_native_body(body).unwrap()).unwrap()
}

#[test]
fn scalar_volume_matches_full_mass_for_closed_prisms_and_legacy_bodies() {
    let origin = cylinder(Vec3::ZERO, Vec3::Z, 5., 10.).unwrap();
    let left = transform(&origin, Vec3::new(-512., 0., 0.), Vec3::ZERO, Vec3::Z, 0.).unwrap();
    let right = transform(&origin, Vec3::new(512., 0., 0.), Vec3::ZERO, Vec3::Z, 0.).unwrap();
    let compound = reopen(&boolean(&left, &right, BoolOp::Union).unwrap().unwrap());
    assert_eq!(compound.shell_count(), 2);
    let scalar = measure_volume(&compound).unwrap();
    let full = measure_mass(&compound).unwrap();
    assert_eq!(scalar.to_bits(), full.volume.to_bits());
    assert!((scalar - 500. * std::f64::consts::PI).abs() < 3e-8);
    assert!(full.area > 0. && full.centroid.is_finite());

    let tilted = cylinder(Vec3::ZERO, Vec3::X, 1., 2.).unwrap();
    let soup = mesh_body(
        &[Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z],
        &[[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]],
    )
    .unwrap();
    for other in [&tilted, &soup] {
        assert_eq!(
            measure_volume(other).unwrap().to_bits(),
            measure_mass(other).unwrap().volume.to_bits()
        );
    }
}

#[test]
fn scalar_volume_does_not_promote_an_open_mesh_to_a_closed_brep() {
    let open = mesh_body(
        &[Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::new(1., 1., 0.)],
        &[[0, 1, 2], [1, 3, 2]],
    )
    .unwrap();
    let preview = nodes::kernel_bridge::BrepValue::new(open, &|| false).unwrap();
    assert!(!preview.is_closed());
    assert!(preview.volume().is_none());
}
