use solidcraft_geom::{Mesh, Vec3};

const RAYS: [Vec3; 3] = [
    Vec3::new(0.5773, 0.5774, 0.5776),
    Vec3::new(-0.6123, 0.3141, 0.7254),
    Vec3::new(0.2718, -0.8414, 0.4673),
];

fn closed_box(center: Vec3, scale: f64) -> Mesh {
    let vertices = [
        [-1., -1., -1.],
        [1., -1., -1.],
        [1., 1., -1.],
        [-1., 1., -1.],
        [-1., -1., 1.],
        [1., -1., 1.],
        [1., 1., 1.],
        [-1., 1., 1.],
    ];
    Mesh {
        positions: vertices
            .into_iter()
            .map(|[x, y, z]| center + Vec3::new(x, y, z) * scale)
            .collect(),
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

#[test]
fn indexed_and_direct_containment_preserve_three_ray_results() {
    let coordinates = [-1.75_f64, -1.25, -0.75, -0.25, 0.125, 0.625, 1.125, 1.625];
    for (center, scale) in [
        (Vec3::ZERO, 1.),
        (Vec3::new(65_536., -32_768., 16_384.), 0.125),
    ] {
        let mesh = closed_box(center, scale);
        let index = mesh.inside_index();
        for x in coordinates {
            for y in coordinates {
                for z in coordinates {
                    let p = center + Vec3::new(x, y, z) * scale;
                    let reference = RAYS
                        .iter()
                        .filter(|ray| mesh.ray_crossings(p, **ray) % 2 == 1)
                        .count()
                        >= 2;
                    let expected = x.abs() < 1. && y.abs() < 1. && z.abs() < 1.;
                    assert_eq!(reference, expected, "{p:?}");
                    assert_eq!(mesh.contains(p), reference, "{p:?}");
                    assert_eq!(index.contains(p), reference, "{p:?}");
                }
            }
        }
    }

    let empty = Mesh::default();
    assert!(!empty.contains(Vec3::ZERO));
    assert!(!empty.inside_index().contains(Vec3::ZERO));
}

#[test]
fn containment_checks_third_ray_when_face_votes_disagree() {
    let step = 1. / 16_777_216.;
    for (center, scale) in [
        (Vec3::ZERO, 1.),
        (Vec3::new(65_536., -32_768., 16_384.), 0.125),
    ] {
        let mesh = closed_box(center, scale);
        let index = mesh.inside_index();
        for (face, expected) in [(-1., [true, false, true]), (1., [false, true, false])] {
            // There is no general inside/outside convention for boundary points.
            // Here both versions must use the same decision when two rays disagree.
            let boundary = center + Vec3::new(face, 0., 0.) * scale;
            let votes = RAYS.map(|ray| !mesh.ray_crossings(boundary, ray).is_multiple_of(2));
            assert_eq!(votes, expected, "{boundary:?}");
            assert_ne!(votes[0], votes[1], "{boundary:?}");
            assert_eq!(mesh.contains(boundary), votes[2], "{boundary:?}");
            assert_eq!(index.contains(boundary), votes[2], "{boundary:?}");

            for (multiplier, inside) in [(1. - step, true), (1. + step, false)] {
                let p = center + Vec3::new(face * multiplier, 0., 0.) * scale;
                let votes = RAYS.map(|ray| !mesh.ray_crossings(p, ray).is_multiple_of(2));
                assert_eq!(votes, [inside; 3], "{p:?}");
                assert_eq!(mesh.contains(p), inside, "{p:?}");
                assert_eq!(index.contains(p), inside, "{p:?}");
            }
        }
    }
}
