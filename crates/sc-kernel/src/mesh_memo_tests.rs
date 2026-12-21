use super::*;
use crate::{BoolOp, boolean, box_solid, cylinder, measure};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

/// A plate with a row of holes and a rounded rim along one edge (so that it is no prism the 2D
/// route would take), as a large body many small regions are cut from.
fn plate() -> Body {
    let rim = cylinder(Vec3::new(0.0, 0.0, 3.0), Vec3::X, 4.0, 300.0).unwrap();
    let mut plate = box_solid(Vec3::ZERO, Vec3::new(300.0, 200.0, 3.0)).unwrap();
    plate = boolean(&plate, &rim, BoolOp::Union).unwrap().unwrap();
    for k in 0..12 {
        let hole = cylinder(Vec3::new(20.0 + 22.0 * k as f64, 100.0, -1.0), Vec3::Z, 2.6, 5.0).unwrap();
        plate = boolean(&plate, &hole, BoolOp::Cut).unwrap().unwrap();
    }
    plate
}

/// Regions cut from a body that keeps its meshes come out as from the body itself, to the bit,
/// and the body is meshed once for all of them.
#[test]
fn regions_cut_from_a_body_keeping_its_meshes_are_unchanged() {
    let plate = plate();
    let kept = plate.keeping_meshes();
    for k in [0.0, 3.0, 7.0] {
        let x = 20.0 + 22.0 * k;
        let region = box_solid(Vec3::new(x - 8.0, 92.0, -2.0), Vec3::new(x + 8.0, 108.0, 5.0)).unwrap();
        let want = boolean(&plate, &region, BoolOp::Intersect).unwrap().unwrap();
        let got = boolean(&kept, &region, BoolOp::Intersect).unwrap().unwrap();
        let (w, g) = (measure(&want).unwrap(), measure(&got).unwrap());
        assert_eq!(got.face_count(), want.face_count(), "region at {x}");
        assert_eq!(g.volume.to_bits(), w.volume.to_bits(), "region at {x}");
        let cut = boolean(&kept, &region, BoolOp::Cut).unwrap().unwrap();
        assert_eq!(
            measure(&cut).unwrap().volume.to_bits(),
            measure(&boolean(&plate, &region, BoolOp::Cut).unwrap().unwrap()).unwrap().volume.to_bits()
        );
    }
    let memo = kept.meshes.as_ref().unwrap();
    assert_eq!(memo.shells.lock().unwrap().len(), 1, "one tolerance, one meshing");
    assert!(!memo.made.lock().unwrap().is_empty());
    // A mesh from the memo is the mesh made afresh.
    let (a, b) = (kept.tessellate_with(0.05, true).unwrap(), plate.tessellate_with(0.05, true).unwrap());
    let (a2, _) = (kept.tessellate_with(0.05, true).unwrap(), ());
    for m in [&a, &a2] {
        assert_eq!(m.triangles, b.triangles);
        assert!(
            m.positions
                .iter()
                .zip(&b.positions)
                .all(|(p, q)| p.x.to_bits() == q.x.to_bits() && p.y.to_bits() == q.y.to_bits() && p.z.to_bits() == q.z.to_bits())
        );
    }
}

/// A copy whose solid was replaced does not take meshes of the solid it replaced.
#[test]
fn a_copy_with_another_solid_makes_its_own_meshes() {
    let kept = plate().keeping_meshes();
    let other = box_solid(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0)).unwrap();
    let mut swapped = kept.clone();
    swapped.solid = other.solid.clone();
    let _ = kept.tessellate_with(0.5, true).unwrap();
    let m = swapped.tessellate_with(0.5, true).unwrap();
    assert_eq!(m.triangles.len(), other.tessellate_with(0.5, true).unwrap().triangles.len());
    assert!(swapped.boolean_meshes(0.01).is_none());
}

/// A cancelled caller neither waits for the mesh memo's lock nor takes a cached mesh, whether
/// another thread is holding the lock to initialize the memo or the mesh is already cached.
#[test]
fn cancelled_tessellation_does_not_wait_for_or_take_the_mesh_memo() {
    let kept = box_solid(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0)).unwrap().keeping_meshes();
    let memo = kept.meshes.as_ref().unwrap();
    let held = Barrier::new(2);
    std::thread::scope(|s| {
        let locker = s.spawn(|| {
            let guard = memo.made.lock().unwrap();
            held.wait();
            std::thread::sleep(Duration::from_millis(1000));
            drop(guard);
        });
        held.wait();
        let started = Instant::now();
        let r = crate::watch::cancellable(Arc::new(|| true), || kept.tessellate(0.5));
        let waited = started.elapsed();
        assert!(r.is_err_and(|e| e.to_string().contains("cancelled")), "cancelled caller must not get a mesh");
        assert!(waited < Duration::from_millis(500), "cancelled caller waited {waited:?} for the memo lock");
        locker.join().unwrap();
    });
    let reference = kept.tessellate(0.5).unwrap();
    assert!(!memo.made.lock().unwrap().is_empty());
    let r = crate::watch::cancellable(Arc::new(|| true), || kept.tessellate(0.5));
    assert!(r.is_err_and(|e| e.to_string().contains("cancelled")), "cancelled caller must not take the cached mesh");
    assert_eq!(kept.tessellate(0.5).unwrap().triangles, reference.triangles);
}

/// Boolean shells in the memo obey the same cancellation rule as tessellations.
#[test]
fn cancelled_boolean_meshes_does_not_wait_for_or_take_the_shell_memo() {
    let kept = box_solid(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0)).unwrap().keeping_meshes();
    let memo = kept.meshes.as_ref().unwrap();
    let held = Barrier::new(2);
    std::thread::scope(|s| {
        let locker = s.spawn(|| {
            let guard = memo.shells.lock().unwrap();
            held.wait();
            std::thread::sleep(Duration::from_millis(1000));
            drop(guard);
        });
        held.wait();
        let started = Instant::now();
        let r = crate::watch::cancellable(Arc::new(|| true), || kept.boolean_meshes(0.05));
        let waited = started.elapsed();
        assert!(r.is_none(), "cancelled caller must not get boolean meshes");
        assert!(waited < Duration::from_millis(500), "cancelled caller waited {waited:?} for the shell memo lock");
        locker.join().unwrap();
    });
    let reference = kept.boolean_meshes(0.05).expect("uncancelled boolean meshes");
    assert!(!memo.shells.lock().unwrap().is_empty());
    let r = crate::watch::cancellable(Arc::new(|| true), || kept.boolean_meshes(0.05));
    assert!(r.is_none(), "cancelled caller must not take cached boolean meshes");
    let cached = kept.boolean_meshes(0.05).expect("cached boolean meshes");
    assert_eq!(cached.len(), reference.len());
}

/// A cached volume is not returned to a caller cancelled before asking.
#[test]
fn cancelled_volume_lookup_does_not_take_the_cached_volume() {
    let body = box_solid(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0)).unwrap();
    let want = body.volume_at(0.05).expect("volume");
    assert!(want > 0.0);
    let r = crate::watch::cancellable(Arc::new(|| true), || body.volume_at(0.05));
    assert!(r.is_none(), "cancelled caller must not get the cached volume");
    assert_eq!(body.volume_at(0.05), Some(want));
}

/// A check that lets the first cancellation check pass (before taking a lock) and says stop
/// from the second (after taking it) on.
fn check_after_first() -> (Arc<dyn Fn() -> bool + Send + Sync>, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    (Arc::new(move || count.fetch_add(1, Ordering::Relaxed) > 0), calls)
}

/// The check before taking a memo's lock passes, and the one after taking it must still keep a
/// cached result away from the cancelled caller.
#[test]
fn cancellation_after_taking_a_cache_lock_keeps_the_cached_result_away() {
    let kept = box_solid(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0)).unwrap().keeping_meshes();
    let mesh = kept.tessellate(0.5).unwrap();
    let shells = kept.boolean_meshes(0.05).expect("boolean meshes");
    let (check, calls) = check_after_first();
    let r = crate::watch::cancellable(check, || kept.tessellate(0.5));
    assert!(r.is_err_and(|e| e.to_string().contains("cancelled")), "cancelled caller must not take the cached mesh");
    assert!(calls.load(Ordering::Relaxed) >= 2);
    assert_eq!(kept.tessellate(0.5).unwrap().triangles, mesh.triangles);
    let (check, calls) = check_after_first();
    let r = crate::watch::cancellable(check, || kept.boolean_meshes(0.05));
    assert!(r.is_none(), "cancelled caller must not take the cached boolean meshes");
    assert!(calls.load(Ordering::Relaxed) >= 2);
    assert_eq!(kept.boolean_meshes(0.05).expect("cached boolean meshes").len(), shells.len());
    let body = box_solid(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0)).unwrap();
    let want = body.volume_at(0.05).expect("volume");
    let (check, calls) = check_after_first();
    let r = crate::watch::cancellable(check, || body.volume_at(0.05));
    assert!(r.is_none(), "cancelled caller must not take the cached volume");
    assert!(calls.load(Ordering::Relaxed) >= 2);
    assert_eq!(body.volume_at(0.05), Some(want));
}
