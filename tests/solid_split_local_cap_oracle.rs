//! Analytic solid-split oracles, independent of the tool's tangential origin.
use solidcraft_geom::{Plane, Vec3};
use solidcraft_kernel::{SplitTool, box_solid, measure_mass, split_body};

fn near(actual: f64, expected: f64, tol: f64) {
    assert!(
        actual.is_finite() && (actual - expected).abs() <= tol,
        "{actual:e} vs {expected:e} (tolerance {tol:e})"
    );
}

#[test]
fn equivalent_plane_origins_preserve_both_native_parts() {
    let b = box_solid(Vec3::ZERO, Vec3::new(10., 20., 30.)).unwrap();
    for shift in [0., 1e9, 1e16, -1e16] {
        for sign in [1., -1.] {
            let origin = Vec3::new(4., shift, -shift);
            let plane = Plane::new(origin, Vec3::Y, Vec3::Z * sign).unwrap();
            let parts = split_body(&b, &SplitTool::Plane(plane)).unwrap();
            assert_eq!(parts.len(), 2, "shift={shift:e}, sign={sign}");
            let mut total = 0.;
            for (i, part) in parts.iter().enumerate() {
                assert!(!part.is_mesh());
                assert_eq!(part.shell_count(), 1);
                let defects = part.validity();
                assert!(defects.is_empty(), "{defects:?}");
                let m = measure_mass(part).unwrap();
                let (lo, hi) = if (i == 0) == (sign > 0.) {
                    (0., 4.)
                } else {
                    (4., 10.)
                };
                near(m.volume, (hi - lo) * 600., 1e-6);
                near(m.bbox.min.x, lo, 1e-6);
                near(m.bbox.max.x, hi, 1e-6);
                near(m.bbox.min.y, 0., 1e-6);
                near(m.bbox.max.y, 20., 1e-6);
                near(m.bbox.min.z, 0., 1e-6);
                near(m.bbox.max.z, 30., 1e-6);
                total += m.volume;
            }
            near(total, 6000., 1e-6);
        }
    }
    // A genuine miss still returns the entire solid.
    let far = Plane::new(Vec3::new(50., 1e16, -1e16), Vec3::Y, Vec3::Z).unwrap();
    let parts = split_body(&b, &SplitTool::Plane(far)).unwrap();
    assert_eq!(parts.len(), 1);
    near(measure_mass(&parts[0]).unwrap().volume, 6000., 1e-6);
}

#[test]
fn resolved_sliver_cannot_be_reported_as_an_unchanged_solid() {
    let b = box_solid(Vec3::ZERO, Vec3::new(10., 20., 30.)).unwrap();
    let cut = 1e-8;
    let plane = Plane::new(Vec3::new(cut, 0., 0.), Vec3::Y, Vec3::Z).unwrap();
    // Current modelling tolerances may refuse this cut. A successful result,
    // however, must contain both parts, not a whole body or an empty sliver.
    if let Ok(parts) = split_body(&b, &SplitTool::Plane(plane)) {
        assert_eq!(parts.len(), 2, "positive analytic sliver was lost");
        let mut total = 0.;
        for (part, want) in parts.iter().zip([cut * 600., (10. - cut) * 600.]) {
            assert!(!part.is_mesh());
            let defects = part.validity();
            assert!(defects.is_empty(), "{defects:?}");
            let v = measure_mass(part).unwrap().volume;
            near(v, want, want * 1e-4);
            total += v;
        }
        near(total, 6000., 1e-6);
    }
}
