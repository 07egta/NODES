//! Adversarial fixtures for the exact inclusion test. Box corners and offsets
//! are powers of two times small integers, so "on the face" and "2^-40 inside"
//! hold exactly for the represented inputs at every scale.
use super::{Hit, direction, inside, ray_crossing};
use crate::model::Mesh;

type P = [f64; 3];

/// Scales near 1e-6, 1 and 1e6.
const SCALES: [f64; 3] = [9.536_743_164_062_5e-7, 1., 1_048_576.];

fn boxes(parts: &[(P, P)]) -> Mesh {
    const T: [[u32; 3]; 12] = [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [3, 7, 6],
        [3, 6, 2],
        [0, 4, 7],
        [0, 7, 3],
        [1, 2, 6],
        [1, 6, 5],
    ];
    let mut mesh = Mesh::default();
    for (lo, hi) in parts {
        let base = mesh.vertices.len() as u32;
        for (x, y, z) in [
            (lo[0], lo[1], lo[2]),
            (hi[0], lo[1], lo[2]),
            (hi[0], hi[1], lo[2]),
            (lo[0], hi[1], lo[2]),
            (lo[0], lo[1], hi[2]),
            (hi[0], lo[1], hi[2]),
            (hi[0], hi[1], hi[2]),
            (lo[0], hi[1], hi[2]),
        ] {
            mesh.vertices.push([x, y, z]);
        }
        mesh.triangles.extend(T.iter().map(|t| t.map(|v| v + base)));
    }
    mesh
}

fn is_inside(mesh: &Mesh, p: P) -> bool {
    inside(mesh, p, &|| false).expect("inclusion decided")
}

#[test]
fn rays_count_only_crossings_ahead_of_the_point() {
    for face in [
        [[-1., -1., 1.], [1., -1., 1.], [0., 1., 1.]],
        [[-1., -1., 1.], [0., 1., 1.], [1., -1., 1.]],
    ] {
        let o = [0., 0., 0.];
        assert_eq!(ray_crossing(o, [0., 0., 0.5], face), Ok(Hit::Cross));
        assert_eq!(ray_crossing(o, [0., 0., -0.5], face), Ok(Hit::Miss));
        assert_eq!(
            ray_crossing([0., 0., 2.], [0., 0., 1.5], face),
            Ok(Hit::Cross)
        );
        assert_eq!(
            ray_crossing([0., 0., 2.], [0., 0., 3.], face),
            Ok(Hit::Miss)
        );
        // Through a corner, along an edge's line, behind the point.
        assert_eq!(ray_crossing(o, [0., 0.5, 0.5], face), Ok(Hit::Touch));
        assert_eq!(ray_crossing(o, [0., -0.5, -0.5], face), Ok(Hit::Miss));
        assert_eq!(ray_crossing(o, [3., 5., 0.], face), Ok(Hit::Miss));
    }
}

#[test]
fn points_2_pow_minus_40_from_faces_and_on_the_boundary_at_1e_minus_6_1_and_1e6() {
    let mut wrong = Vec::new();
    for s in SCALES {
        for shift in [0., 1024. * s] {
            let (lo, hi) = ([shift; 3], [shift + s; 3]);
            let mesh = boxes(&[(lo, hi)]);
            let d = s * 2_f64.powi(-40);
            let mid = shift + 0.5 * s;
            let mut cases = vec![([mid; 3], true), ([shift + 2. * s; 3], false)];
            for axis in 0..3 {
                for (plane, inward) in [(lo[axis], d), (hi[axis], -d)] {
                    let at = |off: f64| {
                        let mut p = [mid; 3];
                        p[axis] = plane + off;
                        p
                    };
                    cases.push((at(inward), true));
                    cases.push((at(-inward), false));
                    cases.push((at(0.), true));
                }
            }
            // Corner and edge midpoint are on the boundary as well.
            cases.push((hi, true));
            cases.push(([lo[0], lo[1], mid], true));
            for (p, want) in cases {
                if is_inside(&mesh, p) != want {
                    wrong.push((s, shift, p, want));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "misclassified: {wrong:?}");
}

#[test]
fn a_slab_2_pow_minus_34_thin_keeps_both_crossings() {
    let mut wrong = Vec::new();
    for s in SCALES {
        let t = s * 2_f64.powi(-34);
        let mesh = boxes(&[([0.; 3], [s, s, t])]);
        for (p, want) in [
            ([0.3 * s, 0.4 * s, -0.25 * s], false),
            ([0.3 * s, 0.4 * s, 0.25 * s], false),
            ([0.3 * s, 0.4 * s, 0.5 * t], true),
        ] {
            if is_inside(&mesh, p) != want {
                wrong.push((s, p, want));
            }
        }
    }
    assert!(wrong.is_empty(), "misclassified: {wrong:?}");
}

#[test]
fn rays_grazing_corners_are_retried_not_counted() {
    // Two outside boxes whose far corners lie exactly on the first two rays,
    // so both rays only touch a corner and leave again.
    let o = [0.1, 0.2, 0.3];
    let ray_point = |k: usize| {
        let d = direction(k);
        [o[0] + d[0], o[1] + d[1], o[2] + d[2]]
    };
    let (q0, q1) = (ray_point(0), ray_point(1));
    let lower = |q: P| q.map(|x| x - 0.25);
    let mesh = boxes(&[(lower(q0), q0), (lower(q1), q1)]);
    assert!(!is_inside(&mesh, o));
    assert!(is_inside(&mesh, q0.map(|x| x - 0.125)));
    assert!(is_inside(&mesh, q1));
}

#[test]
fn non_finite_points_are_refused() {
    let mesh = boxes(&[([0.; 3], [1.; 3])]);
    assert!(inside(&mesh, [f64::NAN, 0.5, 0.5], &|| false).is_err());
    assert!(inside(&mesh, [0.5, f64::INFINITY, 0.5], &|| false).is_err());
}
