use solidcraft_geom::Vec3;
use solidcraft_kernel::{iges_import, measure};

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs().max(1e-9)
}

#[test]
fn linear_iges_paths_keep_model_space_bounds() {
    let read = |s: &str, unit: f64| {
        let i = iges_import(s).unwrap();
        assert!(i.warnings.is_empty(), "{:?}", i.warnings);
        let [b] = i.bodies.as_slice() else {
            panic!("expected one closed solid")
        };
        assert!(b.closed && b.file_faces == 6);
        let m = measure(&b.body).unwrap();
        assert!(
            rel(m.area, 2200. * unit * unit) < 1e-10
                && rel(m.volume, 6000. * unit * unit * unit) < 1e-10
        );
        assert!(m.bbox.min.dist(Vec3::new(5. * unit, -2. * unit, unit)) < 1e-10);
        assert!(
            m.bbox
                .max
                .dist(Vec3::new(15. * unit, 18. * unit, 31. * unit))
                < 1e-10
        );
    };
    read(include_str!("fixtures/iges_linear_paths/control.igs"), 1.0);
    read(
        include_str!("fixtures/iges_linear_paths/linear-path.igs"),
        1.0,
    );
    read(
        include_str!("fixtures/iges_linear_paths/linear-path-inch.igs"),
        25.4,
    );
}

#[test]
fn linear_iges_paths_reject_truncated_point_lists() {
    let input = include_str!("fixtures/iges_linear_paths/malformed-path.igs");
    let i = iges_import(input).unwrap();
    assert!(
        i.warnings
            .iter()
            .any(|w| w.contains("truncated linear path")),
        "{:?}",
        i.warnings
    );
    assert!(i.bodies.iter().all(|b| !b.closed));
}
