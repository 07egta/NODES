//! BUG ZERO Ω02: analytic and adversarial regressions for the shared geometry kernel.
use solidcraft_geom::bspline::{
    BezierPatch, Dir, HPoint, NurbsSurface, check_knots, find_span, insert_knot, weighted_points,
};
use solidcraft_geom::{Aabb2, Aabb3, Plane, Vec2, Vec3};

fn close(actual: f64, expected: f64) {
    assert!(actual.is_finite(), "non-finite result: {actual}");
    if expected == 0.0 {
        assert_eq!(actual, 0.0);
    } else {
        assert!(
            (actual / expected - 1.0).abs() <= 2e-14,
            "actual={actual}, expected={expected}"
        );
    }
}

#[test]
fn norm_matches_pythagoras_across_binary_exponents() {
    // Powers of two preserve the exact 3:4:5 ratio and provide a closed-form oracle.
    for exponent in -1020..=1020 {
        let s = 2_f64.powi(exponent);
        let v = Vec3::new(3.0 * s, 4.0 * s, 0.0);
        close(v.len(), 5.0 * s);
        close(v.dist(Vec3::ZERO), 5.0 * s);
    }
    let tiny = f64::from_bits(1);
    assert_eq!(Vec3::new(tiny, 0.0, 0.0).len(), tiny);
    let unit = Vec3::new(3e200, 4e200, 0.0).normalized().unwrap();
    close(unit.x, 0.6);
    close(unit.y, 0.8);
    close(unit.len(), 1.0);
}

#[test]
fn interpolation_preserves_endpoints_and_finite_convex_hull() {
    let max = f64::MAX;
    let a = Vec3::new(-max, max, 1e300);
    let b = Vec3::new(max, -max, 1.0);
    assert_eq!(a.lerp(b, 0.0), a);
    assert_eq!(a.lerp(b, 1.0), b);
    let p = a.lerp(b, 0.5);
    assert_eq!((p.x, p.y), (0.0, 0.0));
    close(p.z, 5e299);
    let a = Vec2::new(-max, max);
    let b = Vec2::new(max, -max);
    for i in 0..=256 {
        let t = f64::from(i) / 256.0;
        let p = a.lerp(b, t);
        let expected = max * (2.0 * t - 1.0);
        // Absolute error normalized by MAX also works close to zero.
        assert!((p.x / max - expected / max).abs() <= 4e-16);
        assert!((p.y / max + expected / max).abs() <= 4e-16);
    }
}

#[test]
fn boxes_do_not_overflow_centers_or_resurrect_empty_intersections() {
    let max = f64::MAX;
    let tiny = f64::from_bits(1);
    let b2 = Aabb2 {
        min: Vec2::new(max / 2.0, tiny),
        max: Vec2::new(max, tiny),
    };
    close(b2.center().x, max * 0.75);
    assert_eq!(b2.center().y, tiny);
    let b3 = Aabb3 {
        min: Vec3::new(max / 2.0, -max, tiny),
        max: Vec3::new(max, max, tiny),
    };
    close(b3.center().x, max * 0.75);
    assert_eq!(b3.center().y, 0.0);
    assert_eq!(b3.center().z, tiny);
    let good2 = Aabb2 {
        min: Vec2::ZERO,
        max: Vec2::new(4.0, 4.0),
    };
    let good3 = Aabb3 {
        min: Vec3::ZERO,
        max: Vec3::new(4.0, 4.0, 4.0),
    };
    for x in [3.0, f64::NAN] {
        let empty2 = Aabb2 {
            min: Vec2::new(x, 0.0),
            max: Vec2::new(1.0, 1.0),
        };
        let empty3 = Aabb3 {
            min: Vec3::new(x, 0.0, 0.0),
            max: Vec3::new(1.0, 1.0, 1.0),
        };
        assert!(empty2.is_empty() && empty3.is_empty());
        assert!(!good2.meets(&empty2) && !empty2.meets(&good2));
        assert!(!good3.meets(&empty3) && !empty3.meets(&good3));
        assert!(good2.intersection(&empty2).is_empty());
        assert!(empty2.intersection(&good2).is_empty());
        assert!(good3.intersection(&empty3).is_empty());
        assert!(empty3.intersection(&good3).is_empty());
    }
}

#[test]
fn plane_intersection_rejects_unrepresentable_points() {
    let plane = Plane::XY;
    let origin = Vec3::new(0.0, 0.0, -2.0);
    assert!(
        plane
            .intersect_ray(origin, Vec3::new(f64::MAX, 0.0, 1.0))
            .is_none()
    );
    assert!(
        plane
            .intersect_ray(origin, Vec3::new(0.0, 0.0, f64::INFINITY))
            .is_none()
    );
    assert!(
        plane
            .intersect_ray(origin, Vec3::new(f64::NAN, 0.0, 1.0))
            .is_none()
    );
    assert_eq!(plane.intersect_ray(origin, Vec3::Z), Some(Vec3::ZERO));
    assert_eq!(plane.intersect_ray(origin, -Vec3::Z), Some(Vec3::ZERO));
    let cancellation = plane
        .intersect_ray(
            Vec3::new(-f64::MAX, 0.0, -2.0),
            Vec3::new(f64::MAX, 0.0, 1.0),
        )
        .unwrap();
    assert_eq!(cancellation, Vec3::new(f64::MAX, 0.0, 0.0));
}

#[test]
fn spline_guards_reject_bad_arithmetic_and_do_not_alias_rows() {
    let invalid = HPoint {
        x: 1.0,
        y: 2.0,
        z: 3.0,
        w: f64::INFINITY,
    };
    assert!(invalid.project().is_none());
    assert!(weighted_points(&[Vec3::new(f64::MAX, 0.0, 0.0)], &[2.0]).is_err());
    assert!(weighted_points(&[Vec3::new(1e-300, 0.0, 0.0)], &[1e-100]).is_err());
    assert!(check_knots(&[-f64::MAX, f64::MAX]).is_err());
    assert!(find_span(&[], 2, usize::MAX, 0.0).is_none());
    assert!(find_span(&[1.0; 4], 1, 2, 1.0).is_none());
    let knots = vec![0.0, 0.0, 1.0, 1.0];
    assert!(insert_knot(1, &knots, &[invalid, HPoint::ZERO], 0.5).is_err());
    let p = HPoint::weighted(Vec3::new(1.0, 2.0, 3.0), 1.0);
    let patch = BezierPatch {
        s: [0.0, 1.0],
        t: [0.0, 1.0],
        degree: [1, 1],
        ctrl: vec![p; 4],
    };
    assert_eq!(patch.point(1, 1), p);
    assert_eq!(patch.point(2, 0), HPoint::ZERO);
    assert_eq!(patch.point(0, usize::MAX), HPoint::ZERO);
    let surface =
        NurbsSurface::from_homogeneous([1, 1], [knots.clone(), knots], vec![p; 4]).unwrap();
    assert_eq!(surface.point(1, 1), p);
    assert_eq!(surface.point(2, 0), HPoint::ZERO);
    assert_eq!(surface.point(0, usize::MAX), HPoint::ZERO);
}

#[test]
fn rational_bilinear_surface_matches_analytic_plane_after_knot_insertion() {
    let points = [
        Vec3::ZERO,
        Vec3::new(1.0, 0.0, 1.0),
        Vec3::new(0.0, 1.0, 2.0),
        Vec3::new(1.0, 1.0, 3.0),
    ];
    let k = vec![0.0, 0.0, 1.0, 1.0];
    for weight in [1e-100, 1.0, 1e100] {
        let surface =
            NurbsSurface::new([1, 1], [k.clone(), k.clone()], &points, &[weight; 4]).unwrap();
        let refined = surface
            .insert_knot(Dir::S, 0.25)
            .unwrap()
            .insert_knot(Dir::T, 0.75)
            .unwrap();
        for i in 0..=16 {
            for j in 0..=16 {
                let u = f64::from(i) / 16.0;
                let v = f64::from(j) / 16.0;
                let expected = Vec3::new(u, v, u + 2.0 * v);
                for s in [&surface, &refined] {
                    let actual = s.eval(u, v).unwrap();
                    assert!(actual.dist(expected) <= 2e-14, "{actual:?} != {expected:?}");
                }
            }
        }
    }
}
