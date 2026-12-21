use super::*;
use crate::{BoolOp, boolean, box_solid, cylinder, measure, torus};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

/// Most time a cancelled caller may take to answer while another thread meshes the same kept
/// body (that mesh takes about 2 s): it must neither wait for it nor take it from the memo.
const CANCELLED_CACHE_CALL_WITHIN: Duration = Duration::from_millis(500);
/// Most time a cancelled in-flight mesh may still take after its check says stop while another
/// heavy mesh runs beside it.
const STOPS_BESIDE_ANOTHER_JOB_WITHIN: Duration = Duration::from_millis(750);

fn same_mesh(a: &solidcraft_geom::Mesh, b: &solidcraft_geom::Mesh) -> bool {
    a.triangles == b.triangles
        && a.positions.len() == b.positions.len()
        && a.positions
            .iter()
            .zip(&b.positions)
            .all(|(p, q)| p.x.to_bits() == q.x.to_bits() && p.y.to_bits() == q.y.to_bits() && p.z.to_bits() == q.z.to_bits())
}

/// Run `work` with a check that says stop `after` it starts; how long the work took past that.
fn stop_after<T>(after: Duration, work: impl FnOnce() -> T) -> (T, Duration, usize) {
    let stop = Arc::new(AtomicBool::new(false));
    let calls = Arc::new(AtomicUsize::new(0));
    let (flag, counter) = (stop.clone(), calls.clone());
    let check = Arc::new(move || {
        counter.fetch_add(1, Ordering::Relaxed);
        flag.load(Ordering::Relaxed)
    });
    let setter = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(after);
            stop.store(true, Ordering::Relaxed);
            Instant::now()
        })
    };
    let out = crate::watch::cancellable(check, || {
        let r = work();
        assert_eq!(crate::watch::is_cancelled(), stop.load(Ordering::Relaxed));
        r
    });
    let ended = Instant::now();
    let set = setter.join().unwrap();
    (out, ended.saturating_duration_since(set), calls.load(Ordering::Relaxed))
}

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

/// A cancelled caller beside another thread's mesh of the same kept body answers at once with
/// cancellation, not when that mesh finishes, and never takes a cached mesh.
#[test]
fn a_cancelled_mesh_caller_does_not_wait_on_or_take_a_cached_mesh() {
    const TOL: f64 = 0.004;
    let kept = torus(Vec3::ZERO, 100.0, 30.0).unwrap().keeping_meshes();
    let worker_body = kept.clone();
    let working = Arc::new(AtomicBool::new(false));
    let flag = working.clone();
    let (finished_tx, finished_rx) = std::sync::mpsc::channel();
    std::thread::scope(|s| {
        let worker = s.spawn(move || {
            let check = Arc::new(move || {
                flag.store(true, Ordering::Relaxed);
                false
            });
            let mesh = crate::watch::cancellable(check, || worker_body.tessellate(TOL));
            let _ = finished_tx.send(());
            mesh
        });
        let start = Instant::now();
        while !working.load(Ordering::Relaxed) {
            assert!(start.elapsed() < Duration::from_secs(60), "the mesh worker never started");
            std::thread::yield_now();
        }
        let started = Instant::now();
        let e = crate::watch::cancellable(Arc::new(|| true), || kept.tessellate(TOL)).expect_err("cancelled caller must not get a mesh");
        let waited = started.elapsed();
        assert!(e.to_string().contains("cancelled"), "{e}");
        assert!(waited < CANCELLED_CACHE_CALL_WITHIN, "a cancelled caller waited {waited:?} for another thread's mesh");
        assert!(finished_rx.try_recv().is_err(), "the mesh worker finished before the cancelled caller returned");
        let reference = worker.join().expect("mesh worker").expect("uncancelled mesh");
        // The mesh is cached now: a cancelled caller still gets the cancellation error, never
        // the cached mesh, while an uncancelled caller gets the same mesh as before.
        let e = crate::watch::cancellable(Arc::new(|| true), || kept.tessellate(TOL)).expect_err("cancelled caller must not get the cached mesh");
        assert!(e.to_string().contains("cancelled"), "{e}");
        assert!(same_mesh(&kept.tessellate(TOL).unwrap(), &reference));
    });
}

/// A caller started uncancelled beside another thread's mesh of the same kept body is cancelled
/// in its own computation and stops without waiting for or taking the other thread's mesh.
#[test]
fn cancellation_during_an_in_flight_mesh_does_not_take_another_threads_result() {
    const TOL: f64 = 0.004;
    let kept = torus(Vec3::ZERO, 100.0, 30.0).unwrap().keeping_meshes();
    let worker_body = kept.clone();
    let working = Arc::new(AtomicBool::new(false));
    let flag = working.clone();
    let (finished_tx, finished_rx) = std::sync::mpsc::channel();
    std::thread::scope(|s| {
        let worker = s.spawn(move || {
            let check = Arc::new(move || {
                flag.store(true, Ordering::Relaxed);
                false
            });
            let mesh = crate::watch::cancellable(check, || worker_body.tessellate(TOL));
            let _ = finished_tx.send(());
            mesh
        });
        let start = Instant::now();
        while !working.load(Ordering::Relaxed) {
            assert!(start.elapsed() < Duration::from_secs(60), "the mesh worker never started");
            std::thread::yield_now();
        }
        let (r, late, checks) = stop_after(Duration::from_millis(50), || kept.tessellate(TOL));
        let e = r.expect_err("cancelled caller must not get a mesh");
        assert!(e.to_string().contains("cancelled"), "{e}");
        assert!(checks > 0);
        assert!(late < STOPS_BESIDE_ANOTHER_JOB_WITHIN, "kept meshing {late:?} after the stop");
        assert!(finished_rx.try_recv().is_err(), "the mesh worker finished before the cancelled caller returned");
        let reference = worker.join().expect("mesh worker").expect("uncancelled mesh");
        assert!(same_mesh(&kept.tessellate(TOL).unwrap(), &reference));
    });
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
