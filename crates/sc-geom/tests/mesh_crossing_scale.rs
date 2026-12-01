use solidcraft_geom::{Mesh, Vec3};

fn tri(origin: Vec3, r: f64, points: [[f64; 3]; 3], face: u32) -> Mesh {
    Mesh {
        positions: points.into_iter().map(|p| origin + Vec3::from(p) * r).collect(),
        triangles: vec![[0, 1, 2]],
        tri_face: vec![face],
        ..Mesh::default()
    }
}

const FLAT: [[f64; 3]; 3] = [[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]];
const UPRIGHT: [[f64; 3]; 3] = [[-1., 0., -1.], [1., 0., -1.], [0., 0., 1.]];

#[test]
fn tiny_perpendicular_triangles_cross_at_the_requested_tolerance() {
    for r in [1., 2_f64.powi(-12), 2_f64.powi(-18), 2_f64.powi(-22)] {
        for origin in [Vec3::ZERO, Vec3::new(32768., -32768., 32768.)] {
            let a = tri(origin, r, FLAT, 7);
            let b = tri(origin, r, UPRIGHT, 11);
            let tol = r / 256.;
            // The intersection on the X axis is [-r/2,+r/2] relative to the origin.
            assert!(a.crosses(&b, tol) && b.crosses(&a, tol), "scale {r}, origin {origin:?}");
            assert!(!a.crosses_except(&b, tol, |at, fa, fb| {
                assert_eq!((fa, fb), (7, 11));
                assert!(at.dist(origin) < tol);
                true
            }));
            assert!(a.crosses_except(&b, tol, |_, _, _| false));
            assert!(!a.crosses(&b, r), "the user tolerance still excludes a shallow crossing");
        }
    }
}

#[test]
fn tiny_tangent_coplanar_and_degenerate_facets_still_dont_cross() {
    let r = 2_f64.powi(-18);
    let a = tri(Vec3::ZERO, r, FLAT, 7);
    let touch = tri(Vec3::new(0., 0., r), r, UPRIGHT, 11);
    let flat = tri(Vec3::ZERO, r, FLAT, 11);
    let collapsed = tri(Vec3::ZERO, r, [[-1., 0., -1.], [0., 0., 0.], [1., 0., 1.]], 11);
    for b in [touch, flat, collapsed] {
        assert!(!a.crosses(&b, r / 256.));
    }
}
