//! Heal a fillet on one assembly piece without joining or dropping the other closed shell.
use solidcraft_geom::Vec3;
use solidcraft_kernel::history::{Change, FaceOrigin};
use solidcraft_kernel::{Body, box_solid, delete_faces, fillet, measure, union_apart};

fn rounded_and_spare() -> (Body, Body) {
    let cube = box_solid(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0)).unwrap();
    let rounded = fillet(&cube, &[Vec3::new(10.0, 10.0, 5.0)], 2.0).unwrap();
    let spare = box_solid(Vec3::new(20.0, 0.0, 0.0), Vec3::new(24.0, 4.0, 4.0)).unwrap();
    (rounded, spare)
}

fn round_faces(b: &Body) -> Vec<usize> {
    let selected: Vec<_> = (0..b.face_count()).filter(|&i| b.planar_face(i).is_none()).collect();
    assert_eq!(selected.len(), 1);
    selected
}

#[test]
fn healing_one_lump_preserves_the_other_shell_and_its_face_order() {
    let (rounded, spare) = rounded_and_spare();
    let first_count = rounded.face_count();
    let body = union_apart(&[rounded, spare]).unwrap().unwrap();
    assert_eq!(body.shell_count(), 2);
    let result = delete_faces(&body, &round_faces(&body)).unwrap();
    assert_eq!(result.shell_count(), 2);
    assert_eq!(result.face_count(), 12);
    assert!(result.contains(Vec3::new(22.0, 2.0, 2.0)));
    assert!(result.contains(Vec3::new(9.9, 9.9, 5.0)));
    assert!((measure(&result).unwrap().volume - 1064.0).abs() < 1e-7);

    let history = result.history().expect("kernel records retained faces");
    let spare_faces = &history.faces[6..];
    for (i, face) in spare_faces.iter().enumerate() {
        assert_eq!(face.change, Change::Kept);
        assert_eq!(face.origins, [FaceOrigin::Face { operand: 0, face: first_count + i }]);
    }
}

#[test]
fn single_lump_heals_and_an_entire_disjoint_lump_by_itself_is_still_refused() {
    let (rounded, spare) = rounded_and_spare();
    let result = delete_faces(&rounded, &round_faces(&rounded)).unwrap();
    assert_eq!(result.shell_count(), 1);
    assert!((measure(&result).unwrap().volume - 1000.0).abs() < 1e-7);
    let first_count = rounded.face_count();
    let body = union_apart(&[rounded, spare]).unwrap().unwrap();
    let empty_piece: Vec<_> = (first_count..body.face_count()).collect();
    assert!(delete_faces(&body, &empty_piece).is_err());
}

#[test]
fn healing_an_outer_fillet_does_not_fill_the_separate_inner_void() {
    let (rounded, _) = rounded_and_spare();
    let cavity = box_solid(Vec3::new(4.0, 4.0, 4.0), Vec3::new(6.0, 6.0, 6.0)).unwrap();
    let body = solidcraft_kernel::boolean(&rounded, &cavity, solidcraft_kernel::BoolOp::Cut).unwrap().unwrap();
    assert_eq!(body.shell_count(), 2);
    let result = delete_faces(&body, &round_faces(&body)).unwrap();
    assert_eq!(result.shell_count(), 2);
    assert!(!result.contains(Vec3::new(5.0, 5.0, 5.0)));
    assert!((measure(&result).unwrap().volume - 992.0).abs() < 1e-7);
}
