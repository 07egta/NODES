use solidcraft_geom::Vec3;
use solidcraft_kernel::{BoolOp, boolean, box_solid, measure_mass, transform};

#[test]
fn distant_closed_shells_preserve_volume_and_first_moment() {
    let size = 0.125;
    let axis = Vec3::new(1.0, 2.0, 3.0);
    for distance in [10.0, 1e5, 1e6] {
        let w = Vec3::new(distance, distance, -distance);
        let source = box_solid(Vec3::ZERO, Vec3::new(size, 2.0 * size, 4.0 * size)).unwrap();
        let a = transform(&source, w, Vec3::ZERO, axis, 0.637).unwrap();
        let b = transform(&source, -w, Vec3::ZERO, axis, -0.389).unwrap();
        let joined = boolean(&a, &b, BoolOp::Union).unwrap().unwrap();
        assert_eq!(joined.shell_count(), 2);
        let (ma, mb) = (measure_mass(&a).unwrap(), measure_mass(&b).unwrap());
        let mm = measure_mass(&joined).unwrap();
        let v = ma.volume + mb.volume;
        assert!(
            (mm.volume - 0.03125).abs() < 1e-9,
            "distance {distance}: {}",
            mm.volume
        );
        assert!((mm.volume - v).abs() < 1e-12);
        assert!((mm.area - 0.875).abs() < 1e-9);
        let centroid = (ma.centroid * ma.volume + mb.centroid * mb.volume) / v;
        assert!(
            (mm.centroid - centroid).len() < 1e-7,
            "distance {distance}: {:?} vs {centroid:?}",
            mm.centroid
        );
    }
}

#[test]
fn closed_cavity_remains_a_negative_signed_shell() {
    let outer = box_solid(Vec3::new(-5.0, -6.0, -7.0), Vec3::new(5.0, 6.0, 7.0)).unwrap();
    let inner = box_solid(Vec3::new(1.0, -2.0, -3.0), Vec3::new(3.0, 2.0, 3.0)).unwrap();
    let hollow = boolean(&outer, &inner, BoolOp::Cut).unwrap().unwrap();
    assert_eq!(hollow.shell_count(), 2);
    for offset in [Vec3::ZERO, Vec3::new(1e6, -1e6, 1e6)] {
        let b = transform(&hollow, offset, Vec3::ZERO, Vec3::Z, 0.0).unwrap();
        let m = measure_mass(&b).unwrap();
        assert!((m.volume - 1632.0).abs() < 1e-7);
        assert!((m.area - 944.0).abs() < 1e-7);
        let want = offset + Vec3::new(-96.0 / 1632.0, 0.0, 0.0);
        assert!(
            (m.centroid - want).len() < 1e-8,
            "{:?} vs {want:?}",
            m.centroid
        );
    }
}
