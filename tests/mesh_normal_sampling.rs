//! Independent analytic expectations for geometry-derived normal sampling.
use nodes::mesh_tools::normal_sampling::MeshNormalSampler;
use nodes::model::Mesh;
use std::f64::consts::TAU;

fn never() -> bool {
    false
}

fn check(actual: [f64; 3], expected: [f64; 3]) {
    let length = actual[0].hypot(actual[1]).hypot(actual[2]);
    assert!((length - 1.0).abs() < 1e-12, "{actual:?}");
    for (a, e) in actual.into_iter().zip(expected) {
        assert!((a - e).abs() < 1e-12, "{actual:?} != {expected:?}");
    }
}

fn fold() -> Mesh {
    Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., -2., 2.]],
        triangles: vec![[0, 1, 2], [1, 0, 3]],
    }
}

#[test]
fn known_triangle_and_invalid_barycentrics() {
    let mut mesh = fold();
    mesh.triangles.truncate(1);
    let sampler = MeshNormalSampler::new(&mesh, 45.0, &never).unwrap();
    for (u, v) in [(0., 0.), (1., 0.), (0., 1.), (0.25, 0.5), (0.5, 0.5)] {
        check(sampler.sample(0, u, v, &never).unwrap(), [0., 0., 1.]);
    }
    for (u, v) in [(-0.1, 0.5), (0.8, 0.3), (f64::NAN, 0.), (0., f64::INFINITY)] {
        assert!(sampler.sample(0, u, v, &never).is_err());
    }
    assert!(sampler.sample(1, 0., 0., &never).is_err());
    assert!(sampler.sample(0, 0., 0., &|| true).is_err());
    check(
        sampler.sample(0, 0.5, 0.5 + 1e-13, &never).unwrap(),
        [0., 0., 1.],
    );
}

#[test]
fn unequal_area_weights_and_interior_barycentric_normal() {
    let mesh = fold();
    let sampler = MeshNormalSampler::new(&mesh, 60.0, &never).unwrap();
    // Double-area vectors are (0,0,1) and (0,2,2).
    let root13 = 13.0_f64.sqrt();
    let shared = [0., 2. / root13, 3. / root13];
    for u in [0., 0.25, 0.5, 1.] {
        check(sampler.sample(0, u, 0., &never).unwrap(), shared);
        check(sampler.sample(1, 1. - u, 0., &never).unwrap(), shared);
    }
    // Weights (1/4, 1/4, 1/2): two shared corners, one unshared +Z.
    let z = 3. + root13;
    let length = 2.0_f64.hypot(z);
    check(
        sampler.sample(0, 0.25, 0.5, &never).unwrap(),
        [0., 2. / length, z / length],
    );
}

#[test]
fn crease_is_discontinuous_on_the_same_shared_edge() {
    let mesh = fold();
    let sampler = MeshNormalSampler::new(&mesh, 30.0, &never).unwrap();
    let s = std::f64::consts::FRAC_1_SQRT_2;
    for u in [0., 0.25, 0.5, 1.] {
        check(sampler.sample(0, u, 0., &never).unwrap(), [0., 0., 1.]);
        check(
            sampler.sample(1, 1. - u, 0., &never).unwrap(),
            [0., s, s],
        );
    }
}

#[test]
fn regular_cylinder_radial_error_and_smooth_diagonals() {
    let count = 32_u32;
    let mut mesh = Mesh::default();
    for z in [0., 1.] {
        for i in 0..count {
            let t = TAU * f64::from(i) / f64::from(count);
            mesh.vertices.push([t.cos(), t.sin(), z]);
        }
    }
    for i in 0..count {
        let j = (i + 1) % count;
        mesh.triangles.push([i, j, j + count]);
        mesh.triangles.push([i, j + count, i + count]);
    }
    let sampler = MeshNormalSampler::new(&mesh, 30.0, &never).unwrap();
    for i in 0..count {
        let t = TAU * (f64::from(i) + 0.5) / f64::from(count);
        let expected = [t.cos(), t.sin(), 0.];
        let face = (2 * i) as usize;
        check(sampler.sample(face, 0., 0.5, &never).unwrap(), expected);
        check(
            sampler.sample(face + 1, 0.5, 0., &never).unwrap(),
            expected,
        );
        for f in [face, face + 1] {
            let p = mesh.triangles[f].map(|v| mesh.vertices[v as usize]);
            let x = (p[0][0] + p[1][0] + p[2][0]) / 3.;
            let y = (p[0][1] + p[1][1] + p[2][1]) / 3.;
            let n = sampler.sample(f, 1. / 3., 1. / 3., &never).unwrap();
            let radial_dot = (n[0] * x + n[1] * y) / x.hypot(y);
            assert!(radial_dot >= 6.0_f64.to_radians().cos());
            assert!(n[2].abs() < 1e-12);
            assert!((n[0].hypot(n[1]) - 1.).abs() < 1e-12);
        }
    }
}

#[test]
fn point_only_and_duplicate_coordinate_contacts_do_not_smooth() {
    let mut mesh = fold();
    mesh.vertices.push(mesh.vertices[1]);
    mesh.triangles[1][0] = 4;
    let sampler = MeshNormalSampler::new(&mesh, 90.0, &never).unwrap();
    let s = std::f64::consts::FRAC_1_SQRT_2;
    check(sampler.sample(0, 0., 0., &never).unwrap(), [0., 0., 1.]);
    check(sampler.sample(1, 1., 0., &never).unwrap(), [0., s, s]);
}

#[test]
fn non_manifold_edges_and_undefined_faces_are_barriers() {
    let mut mesh = fold();
    mesh.vertices.push([0., -1., -0.5]);
    mesh.triangles.push([1, 0, 4]);
    mesh.triangles.push([0, 0, 1]);
    let sampler = MeshNormalSampler::new(&mesh, 180.0, &never).unwrap();
    check(sampler.sample(0, 0.5, 0., &never).unwrap(), [0., 0., 1.]);
    assert!(sampler.sample(3, 0., 0., &never).is_err());
    assert!(MeshNormalSampler::new(&mesh, -1.0, &never).is_err());
    assert!(MeshNormalSampler::new(&mesh, 45.0, &|| true).is_err());
    mesh.triangles.push([0, 1, 99]);
    assert!(MeshNormalSampler::new(&mesh, 45.0, &never).is_err());
}
