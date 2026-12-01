use nodes::subd::{Cage, EditOp};

fn no() -> bool {
    false
}

fn test_box() -> Cage {
    Cage::box_cage(2_f64.powi(-6), 2_f64.powi(-6), 1., &no).unwrap()
}

fn moving(cage: &Cage, verts: Vec<usize>, d: [f64; 3]) -> Cage {
    cage.edit(
        &EditOp::Move {
            verts,
            d,
            sym: None,
        },
        &no,
    )
    .unwrap()
}

#[test]
fn planar_subd_extrusion_uses_local_area_and_keeps_winding() {
    for o in [0., 950272., -950272.] {
        let c = moving(&test_box(), (0..8).collect(), [o, o, 0.]);
        for (face, dz) in [(0, -0.125), (1, 0.125)] {
            let out = c.extrude_face(face, 0.125, &no).unwrap();
            assert_eq!(out.vertices().len(), 12);
            assert_eq!(out.faces().len(), 10);
            for (&base, &cap) in c.faces()[face].iter().zip(out.faces()[face].iter()) {
                let [x, y, z] = c.vertices()[base as usize];
                assert_eq!(
                    out.vertices()[cap as usize],
                    [x, y, z + dz],
                    "origin {o}, face {face}"
                );
            }
        }
    }
}

#[test]
fn tilted_subd_extrusion_preserves_the_normal_after_translation() {
    let c = test_box();
    let c = moving(&c, vec![4, 7], [0., 0., -2_f64.powi(-8)]);
    let c = moving(&c, vec![5, 6], [0., 0., 2_f64.powi(-8)]);
    for o in [0., 950272., -950272.] {
        let c = moving(&c, (0..8).collect(), [o, o, 0.]);
        let out = c.extrude_face(1, 0.125, &no).unwrap();
        // z = x_local/2 + 1, normal (-1, 0, 2)/sqrt(5).
        let step = 0.125 / 5_f64.sqrt();
        for (&base, &cap) in c.faces()[1].iter().zip(out.faces()[1].iter()) {
            let [x, y, z] = c.vertices()[base as usize];
            let [xp, yp, zp] = out.vertices()[cap as usize];
            assert!(
                (xp - (x - step)).abs() < 2e-10,
                "wrong normal X at origin {o}: {xp}, expected {}",
                x - step
            );
            assert_eq!(yp, y);
            assert!(
                (zp - (z + 2. * step)).abs() < 1e-12,
                "wrong normal Z at origin {o}: {zp}"
            );
        }
    }
}

#[test]
fn actually_collapsed_subd_face_stays_rejected() {
    let h = 2_f64.powi(-7);
    let c = moving(&test_box(), vec![4, 5], [0., h, 0.]);
    let c = moving(&c, vec![6, 7], [0., -h, 0.]);
    assert!(c.extrude_face(1, 0.125, &no).is_err());
}
