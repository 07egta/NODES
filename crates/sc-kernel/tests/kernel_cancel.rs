//! Cooperative cancellation inside the kernel's long work (`watch::cancellable`): a heavy
//! tessellation and a heavy boolean stop soon after their check says stop, leave nothing
//! half-made in a body's caches, and give the same results as before while it says go on.
use solidcraft_geom::Vec3;
use solidcraft_kernel::{self as sk, Body, BoolOp, watch};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// The tests take turns: they share rayon's global pool, and a thread waiting on cancelled work
/// may first finish a long job of another test that it stole (one face of an uncancelled
/// tessellation), which is not the latency these tests measure.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner())
}

/// Most time a cancelled call may still take after its check said stop. The calls below take
/// about 2 s (the tessellation) and 13 s (the boolean) on a laptop core; the kernel looks at its
/// check between grid rows, faces, curve probes and face pairs, and its guarded steps do not
/// start once cancelled. Measured: under 20 ms for the tessellation, mostly under 100 ms and at
/// most about 300 ms for the boolean; the bounds leave room for a loaded test machine.
const TESSELLATION_STOPS_WITHIN: Duration = Duration::from_millis(500);
const BOOLEAN_STOPS_WITHIN: Duration = Duration::from_millis(1500);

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
    let out = watch::cancellable(check, || {
        let r = work();
        assert_eq!(watch::is_cancelled(), stop.load(Ordering::Relaxed));
        r
    });
    let ended = Instant::now();
    let set = setter.join().unwrap();
    (out, ended.saturating_duration_since(set), calls.load(Ordering::Relaxed))
}

fn torus() -> Body {
    sk::torus(Vec3::ZERO, 100.0, 30.0).unwrap()
}

#[test]
fn heavy_tessellation_stops_soon_and_keeps_nothing() {
    let _turn = one_at_a_time();
    const TOL: f64 = 0.004;
    let reference = {
        let t = Instant::now();
        let m = torus().tessellate(TOL).unwrap();
        println!("reference tessellation: {} triangles in {:?}", m.triangles.len(), t.elapsed());
        m
    };
    // A body that keeps its meshes must not keep a cancelled one.
    let kept = torus().keeping_meshes();
    for after in [0, 20, 120, 300] {
        let (r, late, calls) = stop_after(Duration::from_millis(after), || kept.tessellate(TOL));
        println!("stop after {after} ms: late {late:?}, {calls} checks, ok={}", r.is_ok());
        let e = r.expect_err("cancelled tessellation");
        assert!(e.to_string().contains("cancelled"), "{e}");
        assert!(late < TESSELLATION_STOPS_WITHIN, "kept working {late:?} after the stop");
    }
    assert!(same_mesh(&kept.tessellate(TOL).unwrap(), &reference));
    // A check that never says stop changes nothing.
    let never = Arc::new(|| false);
    let watched = watch::cancellable(never, || torus().tessellate(TOL).unwrap());
    assert!(same_mesh(&watched, &reference));
}

#[test]
fn heavy_boolean_stops_soon() {
    let _turn = one_at_a_time();
    let tool = sk::cylinder(Vec3::new(0.0, 0.0, -50.0), Vec3::new(0.3, 0.2, 1.0), 95.0, 100.0).unwrap();
    let stock = torus().keeping_meshes();
    for after in [0, 50, 400, 1500, 3000] {
        let (r, late, calls) = stop_after(Duration::from_millis(after), || sk::boolean(&stock, &tool, BoolOp::Cut));
        println!("stop after {after} ms: late {late:?}, {calls} checks, ok={}", r.is_ok());
        let e = r.expect_err("cancelled boolean");
        assert!(e.to_string().contains("cancelled"), "{e}");
        assert!(late < BOOLEAN_STOPS_WITHIN, "kept working {late:?} after the stop");
    }
}

#[test]
fn booleans_without_a_stop_are_unchanged() {
    let _turn = one_at_a_time();
    let a = sk::box_solid(Vec3::new(-10.0, -8.0, -6.0), Vec3::new(10.0, 8.0, 6.0)).unwrap();
    let b = sk::cylinder(Vec3::new(2.0, 1.0, -20.0), Vec3::new(0.1, 0.0, 1.0), 4.0, 40.0).unwrap();
    let c = sk::sphere(Vec3::new(9.0, 2.0, 3.0), 5.0).unwrap();
    let mesh = |b: &Body| b.tessellate(0.02).unwrap();
    for (x, y, op) in [(&a, &b, BoolOp::Cut), (&a, &c, BoolOp::Union), (&a, &c, BoolOp::Intersect)] {
        let t = Instant::now();
        let plain = sk::boolean(x, y, op).unwrap().unwrap();
        // A check that never says stop changes nothing.
        let never = Arc::new(|| false);
        let watched = watch::cancellable(never, || sk::boolean(x, y, op)).unwrap().unwrap();
        assert_eq!(plain.face_count(), watched.face_count());
        assert!(same_mesh(&mesh(&plain), &mesh(&watched)), "{op:?}");
        // An operand that keeps its meshes keeps none a cancelled boolean cut short.
        let kept = x.keeping_meshes();
        let stopped = watch::cancellable(Arc::new(|| true), || sk::boolean(&kept, y, op));
        assert!(stopped.is_err_and(|e| e.to_string().contains("cancelled")));
        assert!(!watch::is_cancelled());
        let after = sk::boolean(&kept, y, op).unwrap().unwrap();
        assert!(same_mesh(&mesh(&plain), &mesh(&after)), "{op:?} after a cancelled one");
        println!("{op:?}: {:?}", t.elapsed());
    }
}
