//! A round spring's exactly known clearance must not depend on where its arc seams are.
use solidcraft_geom::{Loop2, Plane, Region2, Seg2, Vec2, Vec3};
use solidcraft_kernel::{KernelError, sweep_helix};
use std::f64::consts::{PI, TAU};

fn section() -> (Plane, Region2) {
    let plane = Plane { origin: Vec3::ZERO, x: Vec3::X, y: Vec3::Z };
    let start = PI / 16.0;
    let ring = Loop2 {
        segs: [start, start + PI].into_iter().map(|start| Seg2::Arc { center: Vec2::new(20.0, 0.0), radius: 2.0, start, sweep: PI }).collect(),
    };
    (plane, Region2 { outer: ring, holes: vec![] })
}

#[test]
fn helix_rejects_round_sections_overlapping_after_one_turn() {
    let (plane, region) = section();
    for pitch in [3.96, -3.96, 4.0] {
        match sweep_helix(&plane, &region, Vec3::ZERO, Vec3::Z, pitch, 1.25) {
            Err(KernelError::Invalid(note)) if note.contains("coil runs into itself") && note.contains("4.000 mm") => (),
            Ok(body) => panic!("real overlapping turns were accepted as a body with {} faces", body.face_count()),
            answer => panic!("wanted a 4 mm axial-overlap diagnostic, got {:?}", answer.err()),
        };
    }
}

#[test]
fn helix_keeps_valid_positive_and_negative_pitch() {
    let (plane, region) = section();
    let want = PI * 4.0 * TAU * 20.0 * 1.25;
    for pitch in [4.2, -4.2] {
        let b = sweep_helix(&plane, &region, Vec3::ZERO, Vec3::Z, pitch, 1.25).expect("clear spring");
        let volume = solidcraft_kernel::measure(&b).unwrap().volume;
        assert!((volume - want).abs() / want < 2e-3, "{pitch}: {volume} versus {want}");
    }
}

#[test]
fn a_short_sweep_does_not_need_full_turn_clearance() {
    let (plane, region) = section();
    let b = sweep_helix(&plane, &region, Vec3::ZERO, Vec3::Z, 3.96, 0.5).expect("no complete turn to overlap");
    assert!(b.face_count() >= 4);
}
