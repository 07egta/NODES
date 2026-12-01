use solidcraft_geom::Vec3;
use solidcraft_geom::tess::{EvalSurface, FacePlan, TessPlan};

#[test]
fn translated_weighted_bilinear_patch_keeps_cpu_normals_and_partials() {
    let d = 2_f64.powi(-22);
    let s = EvalSurface::Nurbs {
        degree: [1, 1],
        knots: [vec![0., 0., 1., 1.], vec![0., 0., 1., 1.]],
        count: [2, 2],
        // Cartesian controls (0,0,0), (d,d,0), (d,0,d), (2d,d,d); tensor weights.
        ctrl: vec![[0., 0., 0., 1.], [2. * d, 2. * d, 0., 2.], [4. * d, 0., 4. * d, 4.], [16. * d, 8. * d, 8. * d, 8.]],
        closed: [false, false],
    };
    let uv = vec![[1. / 3., 0.37], [0.7, 0.42], [0.0, 0.0]];
    let plan = TessPlan {
        surfaces: vec![s],
        faces: vec![FacePlan { surface: Some(0), uv: uv.clone(), triangles: vec![[0, 1, 2]], flip: true, ..FacePlan::default() }],
        ..TessPlan::default()
    };
    let expected_normal = Vec3::new(-1., 1., 1.) * (1. / 3_f64.sqrt());
    for o in [0., 950272., -950272.] {
        let shifted = plan.transformed(&[[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.], [o, -o, o, 1.]]);
        let mesh = shifted.evaluate();
        assert_eq!(mesh.triangles, vec![[0, 1, 2]]);
        for (i, &[u, v]) in uv.iter().enumerate() {
            let (p, du, dv) = shifted.surfaces[0].derivs(u, v).unwrap();
            // Separable rational fractions x_s=2u/(1+u) and x_t=4v/(1+3v).
            let (x_s, x_t) = (2. * u / (1. + u), 4. * v / (1. + 3. * v));
            let p_expected = Vec3::new(o + d * (x_s + x_t), -o + d * x_s, o + d * x_t);
            assert!(p.dist(p_expected) <= 3e-10);
            assert!(mesh.positions[i].dist(p_expected) <= 3e-10);
            assert!(mesh.normals[i].dist(expected_normal) < 1e-12, "origin {o}, vertex {i}, wrong normal {:?}", mesh.normals[i]);
            assert!(du.dist(Vec3::new(1., 1., 0.) * (2. * d / (1. + u).powi(2))) < 1e-20);
            assert!(dv.dist(Vec3::new(1., 0., 1.) * (4. * d / (1. + 3. * v).powi(2))) < 1e-20);
        }
    }
}

#[test]
fn unrepresentable_local_shift_preserves_original_finite_partials() {
    let s = EvalSurface::Nurbs {
        degree: [1, 1],
        knots: [vec![0., 0., 10., 10.], vec![0., 0., 1., 1.]],
        count: [2, 2],
        ctrl: vec![[1e308, 0., 0., 1.], [-1e308, 0., 0., 1.], [1e308, 10., 0., 1.], [-1e308, 10., 0., 1.]],
        closed: [false, false],
    };
    let (p, du, dv) = s.derivs(5., 0.5).unwrap();
    assert_eq!(p, Vec3::new(0., 5., 0.));
    assert!((du.x / -2e307 - 1.).abs() < 1e-15);
    assert_eq!(dv, Vec3::new(0., 10., 0.));
}
