//! A boolean of a body with another enclosing exactly the same solid: a ring mirrored across a
//! plane it is symmetric about (the B-rep mirror node joins the copy to the original by
//! default), one part placed twice, or a body with itself. The numerical intersection of a torus
//! with its own mirror image ran for many minutes without stopping for a cancel request.
//!
//! Only a strict boundary identity takes the shortcut. Close but different bodies (a concentric
//! cylinder 0.01 mm thinner, a copy moved by a hair, a solid and the same solid hollowed out)
//! must take the ordinary boolean path, which picks the right side. A partial coincidence - a
//! ring with a boss joined to its mirror image, where only some faces coincide - is not answered
//! here and is tracked separately.

use super::*;
use crate::history::{Change, FaceOrigin};
use crate::{box_solid, cylinder, measure, torus};
use std::f64::consts::PI;
use std::sync::mpsc;
use std::time::Duration;

/// The volume of a torus of ring radius 30 and tube radius 8.
const RING_VOLUME: f64 = 2.0 * PI * PI * 30.0 * 8.0 * 8.0;

/// A torus is symmetric about the YZ plane, but its mirror image has its seams elsewhere.
fn ring_and_mirror() -> (Body, Body) {
    let ring = torus(Vec3::ZERO, 30.0, 8.0).unwrap();
    let mirror = [[-1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
    let mirrored = transform_matrix(&ring, mirror).unwrap();
    (ring, mirrored)
}

/// The coarse chord tolerance a boolean meshes a pair at (its `tol_m`), including the meeting
/// size and the lower clamp.
fn tol_m(a: &Body, b: &Body) -> f64 {
    let size = a.size().max(b.size());
    (size * 5e-4).min(meeting_size(a, b) * 2e-3).max(size * 1e-5)
}

/// [`coincident_operands`] on meshes at the step a boolean of bodies this size checks on.
fn coincident(a: &Body, b: &Body) -> Result<bool> {
    let tol = tol_m(a, b);
    let (ma, mb) = (a.tessellate_with(tol, true)?, b.tessellate_with(tol, true)?);
    coincident_operands(a, b, (&ma, &mb), tol)
}

/// One closed shell, valid, and a positive signed volume.
fn assert_topology(b: &Body) -> f64 {
    assert_eq!(b.shell_count(), 1, "one shell");
    assert!(b.validity().is_empty(), "{:?}", b.validity());
    assert!(b.solid.boundaries().iter().all(|s| s.shell_condition() == mt::ShellCondition::Closed), "closed shells");
    // Finer than a thin result (a 0.01 mm slab or wall) is thick, so its mesh closes.
    let tol = (b.size() * 1e-5).max(1e-6);
    let volume = b.tessellate_with(tol, true).expect("mesh").measure().volume;
    assert!(volume > 0.0, "positive signed volume, got {volume}");
    volume
}

/// The history of an operation that kept the first operand's faces in place.
fn assert_kept_history(result: &Body, operands: &[&Body]) {
    let history = result.history().expect("the fast path records its history");
    assert_eq!(history.operands, operands.len());
    history.check(result, operands).expect("history describes the result");
    for face in &history.faces {
        assert_eq!(face.change, Change::Kept);
        assert!(face.origins.iter().all(|o| matches!(o, FaceOrigin::Face { operand: 0, .. })), "{:?}", face.origins);
    }
}

/// Runs `op` on its own thread and gives up waiting after `limit`; the thread is left running.
fn within<T: Send + 'static>(limit: Duration, op: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(op());
    });
    rx.recv_timeout(limit).ok()
}

#[test]
fn torus_joined_with_its_mirror_image_is_the_torus_and_does_not_hang() {
    let (ring, mirrored) = ring_and_mirror();
    assert!(coincident(&ring, &mirrored).unwrap());
    assert!(coincident(&mirrored, &ring).unwrap());
    let (ca, cb) = (ring.clone(), mirrored.clone());
    // Before the fix these ran for more than ten minutes; they now take a few seconds.
    let results = within(Duration::from_secs(120), move || [BoolOp::Union, BoolOp::Intersect, BoolOp::Cut].map(|op| boolean(&ca, &cb, op)))
        .expect("booleans of a torus with its mirror image must finish");
    let [union, intersect, cut] = results;
    let union = union.unwrap().unwrap();
    let intersect = intersect.unwrap().unwrap();
    for body in [&union, &intersect] {
        let volume = assert_topology(body);
        assert!((volume - RING_VOLUME).abs() < 1e-3 * RING_VOLUME, "{volume} vs {RING_VOLUME}");
        assert_kept_history(body, &[&ring, &mirrored]);
    }
    assert!(cut.unwrap().is_none(), "cutting a solid by itself leaves nothing");
    // The other operand order returns the other operand, with the matching history.
    let (sa, sb) = (mirrored.clone(), ring.clone());
    let swapped = within(Duration::from_secs(120), move || boolean(&sa, &sb, BoolOp::Union))
        .expect("a torus joined with its mirror image, operands swapped, must finish")
        .unwrap()
        .unwrap();
    let volume = assert_topology(&swapped);
    assert!((volume - RING_VOLUME).abs() < 1e-3 * RING_VOLUME, "{volume} vs {RING_VOLUME}");
    assert_kept_history(&swapped, &[&mirrored, &ring]);
}

#[test]
fn two_separately_built_equal_rings_join_into_one() {
    let a = torus(Vec3::ZERO, 30.0, 8.0).unwrap();
    let b = torus(Vec3::ZERO, 30.0, 8.0).unwrap();
    assert!(!a.same_shape(&b));
    assert!(coincident(&a, &b).unwrap());
    assert!(coincident(&b, &a).unwrap());
    let (ca, cb) = (a.clone(), b.clone());
    let joined =
        within(Duration::from_secs(120), move || boolean(&ca, &cb, BoolOp::Union)).expect("a union of two equal rings must finish").unwrap().unwrap();
    let volume = assert_topology(&joined);
    assert!((volume - RING_VOLUME).abs() < 1e-3 * RING_VOLUME, "{volume} vs {RING_VOLUME}");
    assert_kept_history(&joined, &[&a, &b]);
}

#[test]
fn a_body_with_itself_is_the_body_and_cuts_to_nothing() {
    let a = torus(Vec3::ZERO, 30.0, 8.0).unwrap();
    assert!(coincident(&a, &a).unwrap());
    let (ca, cb) = (a.clone(), a.clone());
    let results = within(Duration::from_secs(120), move || [BoolOp::Union, BoolOp::Intersect, BoolOp::Cut].map(|op| boolean(&ca, &cb, op)))
        .expect("booleans of a body with itself must finish");
    let [union, intersect, cut] = results;
    for body in [union.unwrap().unwrap(), intersect.unwrap().unwrap()] {
        let volume = assert_topology(&body);
        assert!((volume - RING_VOLUME).abs() < 1e-3 * RING_VOLUME, "{volume} vs {RING_VOLUME}");
        assert_kept_history(&body, &[&a, &a]);
    }
    assert!(cut.unwrap().is_none(), "cutting a body by itself leaves nothing");
}

#[test]
fn concentric_cylinders_are_not_coincident() {
    let outer = cylinder(Vec3::ZERO, Vec3::Z, 50.0, 100.0).unwrap();
    let inner = cylinder(Vec3::ZERO, Vec3::Z, 49.99, 100.0).unwrap();
    // 0.04% apart: a near pair, not the same solid. The ordinary boolean path must decide,
    // keeping the larger for a union and the smaller for a section.
    assert!(!coincident(&outer, &inner).unwrap());
    assert!(!coincident(&inner, &outer).unwrap());
    let (v_outer, v_inner) = (PI * 50.0 * 50.0 * 100.0, PI * 49.99 * 49.99 * 100.0);
    let (ca, cb) = (outer.clone(), inner.clone());
    let results = within(Duration::from_secs(120), move || [BoolOp::Union, BoolOp::Intersect, BoolOp::Cut].map(|op| boolean(&ca, &cb, op)))
        .expect("booleans of concentric cylinders must finish");
    let [union, intersect, cut] = results;
    let union = union.unwrap().unwrap();
    let intersect = intersect.unwrap().unwrap();
    let cut = cut.unwrap().expect("cutting a tube leaves a wall");
    let (vu, vi, vc) = (assert_topology(&union), assert_topology(&intersect), assert_topology(&cut));
    // A union keeps the larger, a section with the smaller (operand order cannot flip either).
    assert!((vu - v_outer).abs() < 1e-3 * v_outer, "union {vu} vs {v_outer}");
    assert!((vi - v_inner).abs() < 1e-3 * v_inner, "intersection {vi} vs {v_inner}");
    let wall = v_outer - v_inner;
    assert!((vc - wall).abs() < 1e-3 * wall, "cut {vc} vs {wall}");
}

#[test]
fn a_tiny_axial_shift_is_not_coincident_and_cuts_a_slab() {
    let a = cylinder(Vec3::ZERO, Vec3::Z, 50.0, 100.0).unwrap();
    let b = cylinder(Vec3::new(0.0, 0.0, 0.01), Vec3::Z, 50.0, 100.0).unwrap();
    assert!(!coincident(&a, &b).unwrap());
    assert!(!coincident(&b, &a).unwrap());
    let (ca, cb) = (a.clone(), b.clone());
    let cut = within(Duration::from_secs(120), move || boolean(&ca, &cb, BoolOp::Cut))
        .expect("cutting a cylinder by a copy 0.01 mm along it must finish")
        .unwrap()
        .expect("the 0.01 mm slab is material");
    let volume = assert_topology(&cut);
    // A 0.01 mm slab is thinner than the mesh a body this size is measured at, so its volume
    // is only checked as material, far below the whole cylinder rather than a tight value.
    let full = PI * 50.0 * 50.0 * 100.0;
    assert!(volume > 0.0 && volume < 1e-2 * full, "{volume} vs a 0.01 mm slab of {full}");
}

#[test]
fn a_translated_copy_is_not_the_same_body_though_its_volume_is() {
    // A translation keeps the volume exactly, so the volume filter cannot tell the copies
    // apart. The planes differ by more than the surface tolerance, and the cut has the slab.
    let a = box_solid(Vec3::ZERO, Vec3::new(100.0, 100.0, 100.0)).unwrap();
    let b = box_solid(Vec3::new(0.0, 0.0, 0.01), Vec3::new(100.0, 100.0, 100.01)).unwrap();
    let tol = tol_m(&a, &b);
    let (ma, mb) = (a.tessellate_with(tol, true).unwrap(), b.tessellate_with(tol, true).unwrap());
    let (va, vb) = (ma.measure().volume, mb.measure().volume);
    assert!((va - vb).abs() <= 1e-6 * va.max(vb), "the volume filter alone cannot tell them apart");
    assert!(!coincident_operands(&a, &b, (&ma, &mb), tol).unwrap());
    assert!(!coincident_operands(&b, &a, (&mb, &ma), tol).unwrap());
    let cut = boolean(&a, &b, BoolOp::Cut).unwrap().expect("the 0.01 mm slab is material");
    let volume = assert_topology(&cut);
    assert!((volume - 100.0).abs() < 1e-2, "{volume} vs 100");
}

#[test]
fn a_sealed_void_is_not_the_same_body_as_its_outer_solid() {
    let solid = box_solid(Vec3::ZERO, Vec3::new(100.0, 100.0, 100.0)).unwrap();
    let hollow = crate::shell(&solid, &[], 0.01).unwrap();
    assert_eq!((solid.shell_count(), hollow.shell_count()), (1, 2));
    // The two are not the same solid even though one contains the other and the volumes differ
    // by only 0.06%.
    assert!(!coincident(&hollow, &solid).unwrap());
    assert!(!coincident(&solid, &hollow).unwrap());
    // The shell count alone rejects them, before any face is matched.
    let tol = tol_m(&hollow, &solid);
    let (mh, ms) = (hollow.tessellate_with(tol, true).unwrap(), solid.tessellate_with(tol, true).unwrap());
    assert!(!strict_boundary_identity(&hollow, &solid, &mh, &ms).unwrap());
    assert!(!strict_boundary_identity(&solid, &hollow, &ms, &mh).unwrap());
}

#[test]
fn cancellation_is_an_error_not_a_mismatch() {
    let (ring, mirrored) = ring_and_mirror();
    let tol = tol_m(&ring, &mirrored);
    let (ma, mb) = (ring.tessellate_with(tol, true).unwrap(), mirrored.tessellate_with(tol, true).unwrap());
    // The meshes are made first: a cancelled tessellation cannot tell the answer from a
    // cancellation, and the check itself must.
    let cancelled = crate::watch::cancellable(std::sync::Arc::new(|| true), || coincident_operands(&ring, &mirrored, (&ma, &mb), tol));
    match cancelled {
        Err(KernelError::Failed(m)) => assert!(m.contains("cancelled"), "{m}"),
        other => panic!("cancellation must be an error, not a mismatch: {other:?}"),
    }
}

#[test]
fn bodies_that_only_look_alike_are_not_taken_for_one() {
    let a = box_solid(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0)).unwrap();
    let tol = tol_m(&a, &a);
    let moved = |d: f64| box_solid(Vec3::new(d, 0.0, 0.0), Vec3::new(10.0 + d, 10.0, 10.0)).unwrap();
    // Equal volumes side by side; moved by more than the coarse pass allows; moved by less than
    // that but more than the fine pass allows.
    assert!(!coincident(&a, &moved(10.0)).unwrap());
    assert!(!coincident(&a, &moved(3.0 * tol)).unwrap());
    assert!(!coincident(&a, &moved(tol)).unwrap());
    assert!(coincident(&a, &moved(0.0)).unwrap());
    // A ring with a slightly thicker tube (0.6% more volume), and the same ring moved by `tol`.
    let ring = torus(Vec3::ZERO, 30.0, 8.0).unwrap();
    let tol = tol_m(&ring, &ring);
    assert!(!coincident(&ring, &torus(Vec3::ZERO, 30.0, 8.025).unwrap()).unwrap());
    assert!(!coincident(&ring, &torus(Vec3::new(tol, 0.0, 0.0), 30.0, 8.0).unwrap()).unwrap());
    // The union of the side-by-side boxes is still both of them.
    let joined = boolean(&a, &moved(10.0), BoolOp::Union).unwrap().unwrap();
    assert!((measure(&joined).unwrap().volume - 2000.0).abs() < 1e-6 * 2000.0);
}
