//! Independent rational, differential and analytic projection regression tests.
use nodes::{
    surface_curvature::SurfaceJet2,
    surface_kernel::{NurbsSurface, Sample, Surface},
};

fn near(a: f64, b: f64, tolerance: f64) {
    assert!((a - b).abs() <= tolerance, "{a:.17e} != {b:.17e}");
}
fn xyz(a: [f64; 3], b: [f64; 3], tolerance: f64) {
    for (x, y) in a.into_iter().zip(b) {
        near(x, y, tolerance);
    }
}

#[test]
fn rational_knot_refinement_preserves_points_and_first_derivatives() {
    let w = 0.5_f64.sqrt();
    let n = NurbsSurface::new(
        3,
        2,
        2,
        1,
        vec![2., 2., 2., 7., 7., 7.],
        vec![-3., -3., 2., 2.],
        vec![
            [3., 0., 0.],
            [3., 0., 7.],
            [3., 3., 0.],
            [3., 3., 7.],
            [0., 3., 0.],
            [0., 3., 7.],
        ],
        vec![1., 1., w, w, 1., 1.],
    )
    .unwrap();
    let refined = n
        .insert_knot(true, 0.25, &|| false)
        .unwrap()
        .insert_knot(true, 0.25, &|| false)
        .unwrap()
        .insert_knot(false, 0.75, &|| false)
        .unwrap();
    assert_eq!(refined.native_domain(), n.native_domain());
    for i in 0..=20 {
        for j in 0..=20 {
            let (u, v) = (i as f64 / 20., j as f64 / 20.);
            let a = n.evaluate(u, v).unwrap();
            let b = refined.evaluate(u, v).unwrap();
            near(b.point[0].hypot(b.point[1]), 3., 2e-12);
            xyz(a.point, b.point, 2e-12);
            xyz(a.du, b.du, 2e-11);
            xyz(a.dv, b.dv, 2e-11);
        }
    }
    assert!(refined.insert_knot(true, 0.25, &|| false).is_err());
    assert!(n.insert_knot(true, 0., &|| false).is_err());
    assert!(n.insert_knot(false, 1., &|| false).is_err());
    assert!(n.insert_knot(true, f64::NAN, &|| false).is_err());
    assert!(n.insert_knot(true, 0.3, &|| true).is_err());
}

#[test]
fn degree_eight_refinement_and_closed_seam_stay_exact() {
    let mut points = Vec::new();
    for i in 0..9 {
        for j in 0..2 {
            points.push([i as f64, j as f64, (i * i) as f64]);
        }
    }
    let mut ku = vec![0.; 9];
    ku.extend([1.; 9]);
    let n = NurbsSurface::new(9, 2, 8, 1, ku, vec![0., 0., 1., 1.], points, vec![1.; 18]).unwrap();
    let refined = n.insert_knot(true, 0.37, &|| false).unwrap();
    for t in [0., 0.17, 0.37, 0.7, 1.] {
        xyz(
            n.evaluate(t, 0.6).unwrap().point,
            refined.evaluate(t, 0.6).unwrap().point,
            2e-12,
        );
    }
    let vase = Surface::nurbs(NurbsSurface::vase(3., 4., 5., 7.).unwrap());
    let refined = vase.insert_nurbs_knot(true, 0.125, &|| false).unwrap();
    for t in [0., 0.31, 1.] {
        xyz(
            refined.evaluate(0., t).unwrap().point,
            refined.evaluate(1., t).unwrap().point,
            2e-12,
        );
    }
}

#[test]
fn principal_curvature_keeps_the_small_eigenvalue() {
    let jet = SurfaceJet2 {
        first: Sample {
            point: [0.; 3],
            du: [1., 0., 0.],
            dv: [0., 1., 0.],
        },
        duu: [0., 0., 1e-18],
        duv: [0.; 3],
        dvv: [0., 0., 1.],
    };
    let c = jet.curvature().unwrap();
    near(c.principal[0], 1e-18, 1e-30);
    near(c.principal[1], 1., 1e-15);
    near(c.gaussian, 1e-18, 1e-30);

    let near_rank_one = SurfaceJet2 {
        duu: [0., 0., 1.],
        duv: [0., 0., 1.],
        dvv: [0., 0., 1. + f64::EPSILON],
        ..jet
    }
    .curvature()
    .unwrap();
    near(near_rank_one.principal[0], f64::EPSILON / 2., 1e-30);
    near(near_rank_one.gaussian, f64::EPSILON, 1e-30);
}

#[test]
fn analytic_projection_handles_ties_boundaries_and_interior_queries() {
    let sphere = Surface::sphere(3.).unwrap();
    xyz(sphere.closest_point([0.; 3]).unwrap(), [3., 0., 0.], 1e-12);
    xyz(
        sphere.closest_point([0., 0., -2.]).unwrap(),
        [0., 0., -3.],
        1e-12,
    );
    let cylinder = Surface::frustum(2., 2., 6.).unwrap();
    xyz(
        cylinder.closest_point([0., 4., 8.]).unwrap(),
        [0., 2., 6.],
        1e-12,
    );
    xyz(
        cylinder.closest_point([0., 0., 3.]).unwrap(),
        [2., 0., 3.],
        1e-12,
    );
    let cone = Surface::frustum(2., 5., 4.).unwrap();
    // (4,1) projected onto the meridian from (2,0) to (5,4): t=10/25.
    xyz(
        cone.closest_point([4., 0., 1.]).unwrap(),
        [3.2, 0., 1.6],
        1e-12,
    );
    let torus = Surface::torus(5., 2.).unwrap();
    xyz(
        torus.closest_point([0., 0., 0.]).unwrap(),
        [3., 0., 0.],
        1e-12,
    );
    xyz(
        torus.closest_point([0., 5., 0.]).unwrap(),
        [0., 7., 0.],
        1e-12,
    );
    xyz(
        torus.closest_point([5., 0., 1.]).unwrap(),
        [5., 0., 2.],
        1e-12,
    );
    assert!(torus.closest_point([f64::NAN, 0., 0.]).is_err());
    let n = Surface::nurbs(NurbsSurface::panel(4., 5., 3.).unwrap());
    assert!(n.closest_point([0.; 3]).is_err());
}
