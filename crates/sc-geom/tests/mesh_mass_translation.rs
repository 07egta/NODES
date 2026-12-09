use solidcraft_geom::{MassProperties, Mesh, Vec3};

fn cuboid(origin: Vec3, [u, v, w]: [Vec3; 3]) -> Mesh {
    let corner = |a, b, c| origin + u * a + v * b + w * c;
    Mesh {
        positions: vec![
            corner(0., 0., 0.),
            corner(1., 0., 0.),
            corner(1., 1., 0.),
            corner(0., 1., 0.),
            corner(0., 0., 1.),
            corner(1., 0., 1.),
            corner(1., 1., 1.),
            corner(0., 1., 1.),
        ],
        triangles: vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ],
        ..Mesh::default()
    }
}

fn reversed(mut mesh: Mesh) -> Mesh {
    for t in &mut mesh.triangles {
        t.swap(1, 2);
    }
    mesh
}

fn assert_props(got: MassProperties, volume: f64, centroid: Vec3, inertia: [[f64; 3]; 3]) {
    assert!((got.volume - volume).abs() < 1e-8, "{got:?}");
    assert!((got.centroid - centroid).len() < 1e-8, "{got:?}");
    for (actual, expected) in got.inertia.iter().flatten().zip(inertia.iter().flatten()) {
        assert!((actual - expected).abs() < 1e-8, "expected {inertia:?}, got {got:?}");
    }
}

fn diag(a: f64, b: f64, c: f64) -> [[f64; 3]; 3] {
    [[a, 0., 0.], [0., b, 0.], [0., 0., c]]
}

#[test]
fn closed_cuboids_keep_centroid_and_inertia_after_translation_and_rotation() {
    for shift in [Vec3::ZERO, Vec3::new(80_000., -160_000., 240_000.), Vec3::new(2_f64.powi(28), -2_f64.powi(28), 2_f64.powi(28))] {
        let axes = [Vec3::X, Vec3::Y * 2., Vec3::Z * 3.];
        assert_props(cuboid(shift, axes).mass_properties().unwrap(), 6., shift + Vec3::new(0.5, 1., 1.5), diag(6.5, 5., 2.5));

        // Orthogonal edge vectors of lengths 5, 10, 15, rotated by cos=3/5 and sin=4/5.
        // Integer vertices make this an exact represented geometry at each tested offset.
        let axes = [Vec3::new(3., 4., 0.), Vec3::new(-8., 6., 0.), Vec3::new(0., 0., 15.)];
        let rotated_inertia = [[17_312.5, 2_250., 0.], [2_250., 18_625., 0.], [0., 0., 7_812.5]];
        let mesh = cuboid(shift, axes);
        for input in [mesh.clone(), reversed(mesh)] {
            assert_props(input.mass_properties().unwrap(), 750., shift + Vec3::new(-2.5, 5., 7.5), rotated_inertia);
        }
    }
}

#[test]
fn closed_disconnected_components_and_signed_voids_keep_their_meaning() {
    let one = [Vec3::X, Vec3::Y, Vec3::Z];
    for shift in [Vec3::ZERO, Vec3::new(80_000., -160_000., 240_000.)] {
        let mut two = cuboid(shift, one);
        let other = cuboid(shift + Vec3::X * 8., one);
        two.append(&other, 0);
        assert_props(two.mass_properties().unwrap(), 2., shift + Vec3::new(4.5, 0.5, 0.5), diag(1. / 3., 32. + 1. / 3., 32. + 1. / 3.));
        let mut cancelling = cuboid(shift, one);
        cancelling.append(&reversed(other), 0);
        assert!(cancelling.mass_properties().is_none());

        let mut hollow = cuboid(shift, one.map(|axis| axis * 3.));
        hollow.append(&reversed(cuboid(shift + Vec3::new(1., 1., 1.), one)), 0);
        let moment = 40.5 - 1. / 6.;
        assert_props(hollow.mass_properties().unwrap(), 26., shift + Vec3::new(1.5, 1.5, 1.5), diag(moment, moment, moment));
    }
}

#[test]
fn only_referenced_closed_geometry_contributes() {
    let mut mesh = cuboid(Vec3::ZERO, [Vec3::X, Vec3::Y, Vec3::Z]);
    mesh.positions.push(Vec3::new(1e30, -1e30, 1e30));
    assert_props(mesh.mass_properties().unwrap(), 1., Vec3::new(0.5, 0.5, 0.5), diag(1. / 6., 1. / 6., 1. / 6.));
    mesh.triangles.pop();
    assert!(mesh.mass_properties().is_none());
}
