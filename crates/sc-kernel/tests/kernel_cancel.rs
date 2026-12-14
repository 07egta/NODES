//! Cooperative cancellation inside the kernel's long work (`watch::cancellable`): a heavy
//! tessellation and a heavy boolean stop soon after their check says stop, leave nothing
//! half-made in a body's caches, and give the same results as before while it says go on.
use solidcraft_geom::Vec3;
use solidcraft_kernel::{self as sk, BoolOp, Body, watch};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Most time a cancelled call may still take after its check said stop. The heavy calls below
/// take seconds; the kernel looks at its check between grid rows, faces and face pairs.
const STOP_WITHIN: Duration = Duration::from_millis(400);

fn same_mesh(a: &solidcraft_geom::Mesh, b: &solidcraft_geom::Mesh) -> bool {
    a.triangles == b.triangles
        && a.positions.len() == b.positions.len()
        && a.positions.iter().zip(&b.positions).all(|(p, q)| p.x.to_bits() == q.x.to_bits() && p.y.to_bits() == q.y.to_bits() && p.z.to_bits() == q.z.to_bits())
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
        assert!(late < STOP_WITHIN, "kept working {late:?} after the stop");
    }
    assert!(same_mesh(&kept.tessellate(TOL).unwrap(), &reference));
    // A check that never says stop changes nothing.
    let never = Arc::new(|| false);
    let watched = watch::cancellable(never, || torus().tessellate(TOL).unwrap());
    assert!(same_mesh(&watched, &reference));
}

#[test]
fn heavy_boolean_stops_soon() {
    let tool = sk::cylinder(Vec3::new(0.0, 0.0, -50.0), Vec3::new(0.3, 0.2, 1.0), 95.0, 100.0).unwrap();
    let stock = torus().keeping_meshes();
    for after in [0, 50, 400, 1500] {
        let (r, late, calls) = stop_after(Duration::from_millis(after), || sk::boolean(&stock, &tool, BoolOp::Cut));
        println!("stop after {after} ms: late {late:?}, {calls} checks, ok={}", r.is_ok());
        let e = r.expect_err("cancelled boolean");
        assert!(e.to_string().contains("cancelled"), "{e}");
        assert!(late < STOP_WITHIN, "kept working {late:?} after the stop");
    }
}

#[test]
fn booleans_without_a_stop_are_unchanged() {
    let a = sk::sphere(Vec3::ZERO, 10.0).unwrap();
    let b = sk::cylinder(Vec3::new(2.0, 1.0, -20.0), Vec3::new(0.1, 0.0, 1.0), 4.0, 40.0).unwrap();
    let c = sk::torus(Vec3::new(0.0, 0.0, 3.0), 8.0, 2.5).unwrap();
    let mesh = |b: &Body| b.tessellate(0.02).unwrap();
    for (x, y, op) in [(&a, &b, BoolOp::Cut), (&a, &c, BoolOp::Union), (&a, &c, BoolOp::Intersect)] {
        let plain = sk::boolean(x, y, op).unwrap().unwrap();
        let never = Arc::new(|| false);
        let watched = watch::cancellable(never, || sk::boolean(x, y, op)).unwrap().unwrap();
        assert_eq!(plain.face_count(), watched.face_count());
        assert!(same_mesh(&mesh(&plain), &mesh(&watched)), "{op:?}");
    }
}

#[test]
fn zz_sample() {
    let tool = sk::cylinder(Vec3::new(0.0, 0.0, -50.0), Vec3::new(0.3, 0.2, 1.0), 95.0, 100.0).unwrap();
    let stock = torus().keeping_meshes();
    for _ in 0..40 {
        let t = Instant::now();
        let r = watch::cancellable(Arc::new(|| true), || sk::boolean(&stock, &tool, BoolOp::Cut));
        println!("{:?} {}", t.elapsed(), r.is_ok());
    }
}
