//! A boolean of a body with another occupying exactly the same space: a ring mirrored across a
//! plane it is symmetric about (the B-rep mirror node joins the copy to the original by
//! default), or the same part placed twice. The numerical intersection of a torus with its own
//! mirror image ran for many minutes without stopping for a cancel request.

use super::*;
use crate::{box_solid, measure, torus};
use std::f64::consts::PI;
use std::sync::mpsc;
use std::time::Duration;

/// A torus is symmetric about the YZ plane, but its mirror image has its seams elsewhere.
fn ring_and_mirror() -> (Body, Body) {
    let ring = torus(Vec3::ZERO, 30.0, 8.0).unwrap();
    let mirror = [[-1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
    let mirrored = transform_matrix(&ring, mirror).unwrap();
    (ring, mirrored)
}

/// [`coincident_operands`] on meshes at the step a boolean of bodies this size checks on.
fn coincident(a: &Body, b: &Body) -> bool {
    let tol = a.size().max(b.size()) * 5e-4;
    let (ma, mb) = (a.tessellate_with(tol, true).unwrap(), b.tessellate_with(tol, true).unwrap());
    coincident_operands(a, b, (&ma, &mb), tol)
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
    assert!(coincident(&ring, &mirrored));
    let expected = 2.0 * PI * PI * 30.0 * 8.0 * 8.0;
    // Before the fix these ran for more than ten minutes; they now take a few seconds.
    let results = within(Duration::from_secs(120), move || {
        [BoolOp::Union, BoolOp::Intersect, BoolOp::Cut].map(|op| boolean(&ring, &mirrored, op).map(|r| r.map(|b| measure(&b).unwrap().volume)))
    })
    .expect("booleans of a torus with its mirror image must finish");
    let [union, intersect, cut] = results;
    for volume in [union.unwrap().unwrap(), intersect.unwrap().unwrap()] {
        assert!((volume - expected).abs() < 1e-3 * expected, "{volume} vs {expected}");
    }
    assert!(cut.unwrap().is_none(), "cutting a solid by itself leaves nothing");
}

#[test]
fn two_separately_built_equal_rings_join_into_one() {
    let a = torus(Vec3::ZERO, 30.0, 8.0).unwrap();
    let b = torus(Vec3::ZERO, 30.0, 8.0).unwrap();
    assert!(!a.same_shape(&b));
    assert!(coincident(&a, &b));
    let joined = within(Duration::from_secs(120), move || boolean(&a, &b, BoolOp::Union).map(|r| r.map(|b| measure(&b).unwrap().volume)))
        .expect("a union of two equal rings must finish")
        .unwrap()
        .unwrap();
    let expected = 2.0 * PI * PI * 30.0 * 8.0 * 8.0;
    assert!((joined - expected).abs() < 1e-3 * expected, "{joined} vs {expected}");
}

#[test]
fn bodies_that_only_look_alike_are_not_taken_for_one() {
    let a = box_solid(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0)).unwrap();
    let tol = a.size() * 5e-4;
    let moved = |d: f64| box_solid(Vec3::new(d, 0.0, 0.0), Vec3::new(10.0 + d, 10.0, 10.0)).unwrap();
    // Equal volumes side by side; moved by more than the coarse pass allows; moved by less than
    // that but more than the fine pass allows.
    assert!(!coincident(&a, &moved(10.0)));
    assert!(!coincident(&a, &moved(3.0 * tol)));
    assert!(!coincident(&a, &moved(tol)));
    assert!(coincident(&a, &moved(0.0)));
    // A ring with a slightly thicker tube (0.6% more volume), and the same ring moved by `tol`.
    let ring = torus(Vec3::ZERO, 30.0, 8.0).unwrap();
    let tol = ring.size() * 5e-4;
    assert!(!coincident(&ring, &torus(Vec3::ZERO, 30.0, 8.025).unwrap()));
    assert!(!coincident(&ring, &torus(Vec3::new(tol, 0.0, 0.0), 30.0, 8.0).unwrap()));
    // The union of the side-by-side boxes is still both of them.
    let joined = boolean(&a, &moved(10.0), BoolOp::Union).unwrap().unwrap();
    assert!((measure(&joined).unwrap().volume - 2000.0).abs() < 1e-6);
}
