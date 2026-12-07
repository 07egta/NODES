//! Analytic boundary oracles for the existing normalized surface API.
use nodes::surface_kernel::{NurbsSurface, Surface};
use std::f64::consts::{PI, TAU};

fn relative(actual: f64, expected: f64) {
    assert!(
        actual.is_finite() && (actual - expected).abs() <= 2e-12 * expected.abs(),
        "{actual:.17e} != {expected:.17e}"
    );
}

fn point_near(actual: [f64; 3], expected: [f64; 3]) {
    for (a, b) in actual.into_iter().zip(expected) {
        assert!((a - b).abs() <= 1e-11 * (1. + b.abs()), "{a} != {b}");
    }
}

#[test]
fn sphere_near_poles_keeps_nonzero_parallel_and_consistent_derivatives() {
    let r = 7.5;
    let sphere = Surface::sphere(r).unwrap();
    // At these distances the linear term sin(pi*d) = pi*d + O(d^3)
    // is accurate far beyond the relative tolerance, even for the tiny values.
    for v in [1e-20, 1e-15, 1. - f64::EPSILON / 2.] {
        let d = v.min(1. - v);
        let radial = r * PI * d;
        let sign = if v < 0.5 { -1. } else { 1. };
        let sample = sphere.evaluate(0., v).unwrap();
        relative(sample.point[0], radial);
        relative(sample.point[2], sign * r);
        relative(sample.du[1], TAU * radial);
        relative(sample.dv[0], -sign * PI * r);
        relative(sample.dv[2], PI * radial);
        relative(sample.normal().unwrap()[0], radial / r);
        relative(sphere.normal(0., v).unwrap()[0], radial / r);

        let jet = sphere.derivatives2(0., v, &|| false).unwrap();
        assert_eq!(jet.first, sample);
        relative(jet.duu[0], -TAU * TAU * radial);
        relative(jet.duv[1], -sign * TAU * PI * r);
        relative(jet.dvv[0], -PI * PI * radial);
        relative(sphere.uv_condition(0., v).unwrap(), 1. / (2. * PI * d));
        let curvature = sphere.curvature(0., v, &|| false).unwrap();
        relative(curvature.mean, -1. / r);
        relative(curvature.gaussian, 1. / (r * r));
    }
}

#[test]
fn exact_poles_have_geometric_normals_but_no_regular_uv_basis() {
    let sphere = Surface::sphere(7.5).unwrap();
    for (v, sign) in [(0., -1.), (1., 1.)] {
        for u in [0., 0.13, 0.5, 0.81, 1.] {
            let sample = sphere.evaluate(u, v).unwrap();
            assert_eq!(sample.point, [0., 0., sign * 7.5]);
            assert_eq!(sample.du, [0.; 3]);
            assert_eq!(sphere.normal(u, v).unwrap(), [0., 0., sign]);
            assert!(sample.normal().is_err());
            assert!(sphere.uv_condition(u, v).is_err());
            assert!(sphere.derivatives2(u, v, &|| false).is_err());
            assert!(sphere.iso_geometry(false, v).is_err());
        }
    }
}

#[test]
fn periodic_seams_preserve_the_last_representable_interior_angle() {
    let u = 1. - f64::EPSILON / 2.;
    // Since |theta| < 1e-15, sin(theta) differs from theta by less than 1e-45.
    let theta = -TAU * (1. - u);
    let cylinder = Surface::frustum(3., 3., 7.).unwrap();
    let sphere = Surface::sphere(5.).unwrap();
    let torus = Surface::torus(4., 1.).unwrap();
    for (surface, radius) in [(&cylinder, 3.), (&sphere, 5.), (&torus, 3.)] {
        let sample = surface.evaluate(u, 0.5).unwrap();
        relative(sample.point[1], radius * theta);
        relative(sample.du[0], -TAU * radius * theta);
        relative(
            surface.derivatives2(u, 0.5, &|| false).unwrap().duu[1],
            -TAU * TAU * radius * theta,
        );
        assert_eq!(
            surface.evaluate(0., 0.5).unwrap(),
            surface.evaluate(1., 0.5).unwrap()
        );
        assert_eq!(
            surface.derivatives2(0., 0.5, &|| false).unwrap(),
            surface.derivatives2(1., 0.5, &|| false).unwrap()
        );
    }
    relative(cylinder.normal(u, 0.5).unwrap()[1], theta);
    relative(sphere.normal(u, 0.5).unwrap()[1], theta);
    relative(torus.normal(u, 0.5).unwrap()[1], -theta);

    let sample = torus.evaluate(0., u).unwrap();
    relative(sample.point[2], theta);
    relative(sample.dv[0], -TAU * theta);
    relative(
        torus.derivatives2(0., u, &|| false).unwrap().dvv[2],
        -TAU * TAU * theta,
    );
    relative(torus.normal(0., u).unwrap()[2], theta);
    assert_eq!(
        torus.derivatives2(0.23, 0., &|| false).unwrap(),
        torus.derivatives2(0.23, 1., &|| false).unwrap()
    );
    relative(
        torus.iso_geometry(false, u).unwrap().point(0.).unwrap()[2],
        theta,
    );
}

#[test]
fn frustum_preserves_both_endpoint_radii_even_with_large_radius_ratio() {
    for (r0, r1) in [(1e6, 0.001), (0.001, 1e6)] {
        let surface = Surface::frustum(r0, r1, 7.).unwrap();
        for (v, r) in [(0., r0), (1., r1)] {
            let sample = surface.evaluate(0., v).unwrap();
            assert_eq!(sample.point, [r, 0., 7. * v]);
            relative(sample.du[1], TAU * r);
            relative(
                surface.derivatives2(0., v, &|| false).unwrap().duu[0],
                -TAU * TAU * r,
            );
        }
    }
}

#[test]
fn normalized_domain_transposition_swaps_tangents_and_flips_normal() {
    let n = NurbsSurface::new(
        2,
        2,
        1,
        1,
        vec![2., 2., 7., 7.],
        vec![-4., -4., 3., 3.],
        vec![[0., 0., 0.], [0., 3., 0.], [2., 0., 0.], [2., 3., 0.]],
        vec![1.; 4],
    )
    .unwrap();
    assert_eq!(n.native_domain(), [[2., 7.], [-4., 3.]]);
    assert_eq!(
        n.transposed().unwrap().native_domain(),
        [[-4., 3.], [2., 7.]]
    );
    let surface = Surface::nurbs(n);
    let flipped = surface.transposed().unwrap();
    for s in [&surface, &flipped] {
        assert_eq!(s.domain(), [[0., 1.], [0., 1.]]);
    }
    for (u, v) in [(0., 0.), (0.2, 0.7), (1., 0.), (0., 1.), (1., 1.)] {
        let a = surface.evaluate(u, v).unwrap();
        let b = flipped.evaluate(v, u).unwrap();
        point_near(a.point, [2. * u, 3. * v, 0.]);
        point_near(b.point, [2. * u, 3. * v, 0.]);
        point_near(a.du, [2., 0., 0.]);
        point_near(a.dv, [0., 3., 0.]);
        point_near(b.du, [0., 3., 0.]);
        point_near(b.dv, [2., 0., 0.]);
        point_near(surface.normal(u, v).unwrap(), [0., 0., 1.]);
        point_near(flipped.normal(v, u).unwrap(), [0., 0., -1.]);
    }
}

#[test]
fn closed_rational_cylinder_seam_and_unsupported_transpose_are_explicit() {
    let surface = Surface::nurbs(NurbsSurface::vase(5., 5., 5., 7.).unwrap());
    for v in [0., 0.2, 1.] {
        for u in [0., 1.] {
            point_near(
                surface.evaluate(u, v).unwrap().point,
                [5., 0., 7. * v],
            );
            point_near(surface.normal(u, v).unwrap(), [1., 0., 0.]);
        }
    }
    // Closed-V NURBS and transposed analytic surfaces are not representable
    // in this API. Do not silently change their geometry or domain.
    assert!(surface.transposed().is_err());
    assert!(Surface::sphere(5.).unwrap().transposed().is_err());
}

#[test]
fn nonperiodic_bounds_and_invalid_uv_are_not_silently_wrapped() {
    for surface in [Surface::sphere(5.).unwrap(), Surface::torus(4., 1.).unwrap()] {
        for t in [-1e-10, 1. + f64::EPSILON, f64::NAN, f64::INFINITY] {
            for (u, v) in [(t, 0.5), (0.5, t)] {
                assert!(surface.evaluate(u, v).is_err());
                assert!(surface.normal(u, v).is_err());
                assert!(surface.derivatives2(u, v, &|| false).is_err());
            }
        }
        assert!(surface.derivatives2(0.2, 0.3, &|| true).is_err());
    }
}

#[test]
fn collapsed_nurbs_edge_does_not_fabricate_a_normal() {
    let surface = Surface::nurbs(
        NurbsSurface::bilinear([0.; 3], [0., 1., 0.], [0.; 3], [1., 1., 0.]).unwrap(),
    );
    point_near(surface.evaluate(0.5, 0.).unwrap().point, [0.; 3]);
    assert!(surface.normal(0.5, 0.).is_err());
    assert!(surface.uv_condition(0.5, 0.).is_err());
    point_near(surface.normal(0.5, 0.5).unwrap(), [0., 0., 1.]);
}
