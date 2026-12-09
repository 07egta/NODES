//! Architecture Ω07: deterministic adversarial tests run by the root package CI.
use solidcraft_geom::Vec3;
use solidcraft_geom::bspline::{BezierPatch, HPoint, NurbsSurface, find_span, weighted_points};
use solidcraft_kernel::fuzz::check_volume_identity;

fn unit_surface() -> NurbsSurface {
    NurbsSurface::new(
        [1, 1],
        [vec![0., 0., 1., 1.], vec![0., 0., 1., 1.]],
        &[
            Vec3::new(1., 2., 3.),
            Vec3::new(4., 5., 6.),
            Vec3::new(7., 8., 9.),
            Vec3::new(10., 11., 12.),
        ],
        &[1.; 4],
    )
    .unwrap()
}

#[test]
fn homogeneous_projection_never_accepts_nonfinite_input() {
    for w in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN, 0., -0.] {
        assert!(
            HPoint {
                x: 1.,
                y: 2.,
                z: 3.,
                w,
            }
            .project()
            .is_none()
        );
    }
    let p = Vec3::new(1., 2., 3.);
    for w in [0.5, 1., 2., -2.] {
        assert_eq!(HPoint::weighted(p, w).project(), Some(p));
    }
    assert!(weighted_points(&[Vec3::new(f64::MAX, 0., 0.)], &[2.]).is_err());
    assert!(weighted_points(&[p], &[f64::NAN]).is_err());
    assert!(weighted_points(&[p], &[]).is_err());
    assert!(weighted_points(&[p], &[2.]).is_ok());
}

#[test]
fn spline_indices_are_checked_even_at_usize_limits() {
    let s = unit_surface();
    let patch = BezierPatch {
        s: [0., 1.],
        t: [0., 1.],
        degree: [1, 1],
        ctrl: s.homogeneous().to_vec(),
    };
    for i in [0, 1, 2, usize::MAX / 2, usize::MAX] {
        for j in [0, 1, 2, usize::MAX / 2, usize::MAX] {
            let valid = i < 2 && j < 2;
            assert_eq!(s.try_point(i, j).is_some(), valid);
            assert_eq!(patch.try_point(i, j).is_some(), valid);
            assert_eq!(s.try_point(i, j), patch.try_point(i, j));
            if !valid {
                assert_eq!(s.point(i, j), HPoint::ZERO);
                assert_eq!(patch.point(i, j), HPoint::ZERO);
            }
        }
    }
    let oversized = BezierPatch {
        degree: [usize::MAX, usize::MAX],
        ..patch
    };
    assert!(oversized.try_point(0, 0).is_none());
    let knots = [0., 0., 1., 1.];
    assert_eq!(find_span(&knots, 1, 2, 0.5), Some(1));
    assert_eq!(find_span(&knots, 1, 2, 1.), Some(1));
    assert_eq!(find_span(&knots, 1, usize::MAX, 0.5), None);
    assert_eq!(find_span(&[0.; 4], 1, 2, 0.), None);
    assert_eq!(
        find_span(&[0., 0., f64::INFINITY, f64::INFINITY], 1, 2, 0.5),
        None
    );
}

#[test]
fn nurbs_rejects_invalid_constructor_and_parameters() {
    let points = [Vec3::new(1., 2., 3.); 4];
    let good = vec![0., 0., 1., 1.];
    for bad in [
        vec![0., 0., 0., 0.],
        vec![0., 1., 0., 1.],
        vec![0., f64::NAN, 1., 1.],
        vec![0., 0., f64::INFINITY, f64::INFINITY],
        vec![],
    ] {
        assert!(NurbsSurface::new([1, 1], [bad, good.clone()], &points, &[1.; 4]).is_err());
    }
    let s = unit_surface();
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1., 2.] {
        assert!(s.eval(bad, 0.5).is_err());
        assert!(s.eval(0.5, bad).is_err());
    }
    assert!(s.eval(0.5, 0.5).is_ok());
}

#[test]
fn boolean_volume_oracle_is_scale_invariant_and_rejects_overflow() {
    for scale in [1e-300, 1e-100, 1., 1e100, 1e300] {
        let correct = [3., 2., 4., 1., 2.].map(|v| v * scale);
        let incorrect = [3., 2., 4., 1., 1.].map(|v| v * scale);
        assert!(check_volume_identity(correct).is_ok());
        assert!(check_volume_identity(incorrect).is_err());
    }
    let m = f64::MAX;
    assert!(check_volume_identity([m, m, m, m, 0.]).is_ok());
    assert!(check_volume_identity([m, m, 0., 0., 0.]).is_err());
    assert!(check_volume_identity([1., 1., f64::INFINITY, 0., 1.]).is_err());
    assert!(check_volume_identity([1., 1., f64::NAN, 0., 1.]).is_err());
    assert!(check_volume_identity([1., 1., 2., -1., 1.]).is_err());
    assert!(check_volume_identity([0.; 5]).is_err());
}
