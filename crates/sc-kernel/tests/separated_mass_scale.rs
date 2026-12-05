//! Regression coverage for enclosed curved shells in a wide exact assembly.

use solidcraft_geom::Vec3;
use solidcraft_kernel::{
    Body, BoolOp, boolean, box_solid, cylinder, decode_native_body, encode_native_body, measure, measure_mass, transform, union_apart,
};

fn assert_close(got: f64, want: f64, tol: f64, tag: &str) {
    assert!((got - want).abs() <= tol, "{tag}: {got:.15} vs {want:.15}, tol {tol:.4e}");
}

fn verify_compound(left: &Body, right: &Body, shells: usize, analytic_volume: f64) {
    let lm = measure_mass(left).unwrap();
    let rm = measure_mass(right).unwrap();
    let expected = lm.volume + rm.volume;
    let centre = (lm.centroid * lm.volume + rm.centroid * rm.volume) / expected;
    let compound = union_apart(&[left.clone(), right.clone()]).unwrap().unwrap();
    let kept = compound.keeping_meshes();
    let mesh_before = kept.tessellate_with(0.001, true).unwrap();
    let bytes = encode_native_body(&compound).unwrap();
    let reloaded = decode_native_body(&bytes).unwrap();
    assert_eq!(bytes, encode_native_body(&reloaded).unwrap());
    assert_eq!(compound.history(), reloaded.history());
    assert_eq!(compound.inspection_topology().unwrap(), reloaded.inspection_topology().unwrap());
    assert_eq!(compound.shell_count(), shells);
    for body in [&compound, &kept, &reloaded] {
        let measured = measure_mass(body).unwrap();
        let full = measure(body).unwrap();
        println!(
            "shells {shells}, expected {expected:.15}, analytic {analytic_volume:.15}, actual {:.15}, x {:.9} (wanted {:.9})",
            measured.volume, measured.centroid.x, centre.x
        );
        assert_close(measured.volume, analytic_volume, 5e-4 * analytic_volume, "analytic volume");
        assert_close(measured.volume, expected, expected * 1e-4, "recombined volume");
        assert_close(measured.centroid.x, centre.x, 10.0, "centroid X");
        assert_close(measured.centroid.y, centre.y, 1e-3, "centroid Y");
        assert_close(measured.centroid.z, centre.z, 1e-3, "centroid Z");
        assert_close(measured.area, lm.area + rm.area, (lm.area + rm.area) * 1e-4, "area");
        assert_eq!(measured.volume.to_bits(), full.volume.to_bits());
        assert_eq!(measured.area.to_bits(), full.area.to_bits());
        assert_eq!(measured.centroid, full.centroid);
        assert_eq!(measured.bbox.min, full.bbox.min);
        assert_eq!(measured.bbox.max, full.bbox.max);
    }
    let mesh_after = kept.tessellate_with(0.001, true).unwrap();
    assert_eq!(mesh_before.triangles, mesh_after.triangles);
    assert_eq!(mesh_before.positions, mesh_after.positions);
}

#[test]
fn cylinder_compound_keeps_mass_when_separation_dwarfs_the_shells() {
    let a = cylinder(Vec3::new(-65_536.0, 0., 0.), Vec3::Z, 5.0, 10.).unwrap();
    let b = cylinder(Vec3::new(65_536.0, 0., 0.), Vec3::Z, 5.0, 10.).unwrap();
    verify_compound(&a, &b, 2, 500.0 * std::f64::consts::PI);
}

#[test]
fn widely_spaced_shells_keep_cavity_signed() {
    let block = box_solid(Vec3::ZERO, Vec3::new(10., 10., 10.)).unwrap();
    let cavity = cylinder(Vec3::new(3.0, 4.0, 2.0), Vec3::Z, 1.5, 5.).unwrap();
    let hollow = boolean(&block, &cavity, BoolOp::Cut).unwrap().unwrap();
    assert_eq!(hollow.shell_count(), 2);
    let hollow = transform(&hollow, Vec3::new(-60_000., 0., 0.), Vec3::ZERO, Vec3::Z, 0.0).unwrap();
    let b = cylinder(Vec3::new(80_000.0, 0., 0.), Vec3::Z, 3.0, 10.).unwrap();
    verify_compound(&hollow, &b, 3, 1000.0 + (90.0 - 11.25) * std::f64::consts::PI);
}
