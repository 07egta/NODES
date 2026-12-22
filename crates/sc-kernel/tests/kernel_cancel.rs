//! Cooperative cancellation inside the kernel's long work (`watch::cancellable`): a heavy
//! tessellation and a heavy boolean stop soon after their check says stop, leave nothing
//! half-made in a body's caches, and give the same results as before while it says go on.
use solidcraft_geom::Vec3;
use solidcraft_kernel::{self as sk, Body, BoolOp, watch};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// Most time a cancelled call may still take after its check said stop. The calls below take
/// about 2 s (the tessellation) and 13 s (the boolean) on a laptop core; the kernel looks at its
/// check between grid rows, faces, curve probes and face pairs, and its guarded steps do not
/// start once cancelled. Measured: under 20 ms for the tessellation, mostly under 100 ms and at
/// most about 300 ms for the boolean; the bounds leave room for a loaded test machine.
const TESSELLATION_STOPS_WITHIN: Duration = Duration::from_millis(500);
const BOOLEAN_STOPS_WITHIN: Duration = Duration::from_millis(1500);
/// Most time a stopped tessellation may still take while another heavy job runs beside it, and
/// most time a new job may wait for a worker there. Measured with all these tests at once on a
/// 4-core machine already loaded 7 to 8: at most about 30 ms and 22 ms (on rayon's shared pool:
/// up to 0.54 s and 0.42 s). The bounds are kept wide so that a busy machine does not fail them;
/// `jobs_under_checks_never_share_workers` checks, without a clock, why these stay short.
const STOPS_BESIDE_ANOTHER_JOB_WITHIN: Duration = Duration::from_millis(750);
const NEW_JOB_STARTS_WITHIN: Duration = Duration::from_millis(500);
/// Most time a cancelled caller may take to answer while another thread meshes the same kept
/// body (that mesh takes about 2 s): it must neither wait for it nor take it from the memo.
const CANCELLED_CACHE_CALL_WITHIN: Duration = Duration::from_millis(500);

/// The two tests that run heavy jobs on every core and time their stops in wall-clock time take
/// turns: beside two heavy jobs the boolean's longest step between two checks (0.3 to 0.5 s alone,
/// single-threaded) runs three to four times slower and passes its bound. They need it for the
/// cores alone: each job's parallel work runs on workers of its own, so jobs beside each other no
/// longer hold up each other's stops (which the second of them checks); the other tests run beside
/// them freely.
static HEAVY_TIMING: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn heavy_timing() -> std::sync::MutexGuard<'static, ()> {
    HEAVY_TIMING.lock().unwrap_or_else(|e| e.into_inner())
}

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

/// A cancelled caller beside another thread's mesh of the same kept body answers at once with
/// cancellation, not when that mesh finishes, and never takes a cached mesh.
#[test]
fn a_cancelled_mesh_caller_does_not_wait_on_or_take_a_cached_mesh() {
    const TOL: f64 = 0.004;
    let kept = torus().keeping_meshes();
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
            let mesh = watch::cancellable(check, || worker_body.tessellate(TOL));
            let _ = finished_tx.send(());
            mesh
        });
        let start = Instant::now();
        while !working.load(Ordering::Relaxed) {
            assert!(start.elapsed() < Duration::from_secs(60), "the mesh worker never started");
            std::thread::yield_now();
        }
        let started = Instant::now();
        let e = watch::cancellable(Arc::new(|| true), || kept.tessellate(TOL)).expect_err("cancelled caller must not get a mesh");
        let waited = started.elapsed();
        assert!(e.to_string().contains("cancelled"), "{e}");
        assert!(waited < CANCELLED_CACHE_CALL_WITHIN, "a cancelled caller waited {waited:?} for another thread's mesh");
        assert!(finished_rx.try_recv().is_err(), "the mesh worker finished before the cancelled caller returned");
        let reference = worker.join().expect("mesh worker").expect("uncancelled mesh");
        // The mesh is cached now: a cancelled caller still gets the cancellation error, never
        // the cached mesh, while an uncancelled caller gets the same mesh as before.
        let e = watch::cancellable(Arc::new(|| true), || kept.tessellate(TOL)).expect_err("cancelled caller must not get the cached mesh");
        assert!(e.to_string().contains("cancelled"), "{e}");
        assert!(same_mesh(&kept.tessellate(TOL).unwrap(), &reference));
    });
}

/// A caller started uncancelled beside another thread's mesh of the same kept body is cancelled
/// in its own computation and stops without waiting for or taking the other thread's mesh.
#[test]
fn cancellation_during_an_in_flight_mesh_does_not_take_another_threads_result() {
    const TOL: f64 = 0.004;
    let kept = torus().keeping_meshes();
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
            let mesh = watch::cancellable(check, || worker_body.tessellate(TOL));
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

#[test]
fn heavy_boolean_stops_soon() {
    let _turn = heavy_timing();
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

/// Two heavy jobs at once, each under a check of its own (two evaluations, or an evaluation and
/// an import): stopping one frees its workers within the usual time, and a job started beside
/// the other one is not queued behind its work. Each job's parallel pieces run on workers of its
/// own (`truck_meshalgo::cancel::isolated`). On rayon's shared pool a worker of the stopped job,
/// waiting for its last pieces, could steal a face of the other job and had to finish it first
/// (measured up to 0.54 s past the stop here), and a new job waited for a free worker until one
/// of the other job's faces was done (up to 0.42 s before it started, and 2.5 to 3.4 s for a
/// job of 0.15 s beside a torus at 0.002).
#[test]
fn a_stopped_job_beside_another_stops_soon_and_holds_up_nothing() {
    let _turn = heavy_timing();
    let sphere = || sk::sphere(Vec3::ZERO, 100.0).unwrap();
    let never = || -> Arc<dyn Fn() -> bool + Send + Sync> { Arc::new(|| false) };
    // A small job; how long until it is meshing on a worker (its check is first asked off the
    // calling thread), and how long it takes.
    let small = || {
        let body = sphere();
        let (caller, started) = (std::thread::current().id(), Arc::new(OnceLock::new()));
        let first = started.clone();
        let check = Arc::new(move || {
            if std::thread::current().id() != caller {
                first.get_or_init(Instant::now);
            }
            false
        });
        let t = Instant::now();
        watch::cancellable(check, || body.tessellate(0.05).unwrap());
        let took = t.elapsed();
        (started.get().map_or(took, |at| at.saturating_duration_since(t)), took)
    };
    small();
    let (_, small_alone) = small();
    // The other job: one fine sphere after another (six faces each, as nodes of an evaluation),
    // so that it always has faces waiting for a worker.
    const OTHER_TOL: f64 = 0.004;
    let t = Instant::now();
    let reference = sphere().tessellate(OTHER_TOL).unwrap();
    println!("alone: one sphere of the other job {:?}, a small job {small_alone:?}", t.elapsed());
    let stopping = AtomicBool::new(false);
    std::thread::scope(|s| {
        let other = s.spawn(|| {
            let mut rounds = 0;
            while rounds == 0 || !stopping.load(Ordering::Relaxed) {
                let m = watch::cancellable(never(), || sphere().tessellate(OTHER_TOL).unwrap());
                // Whatever ran beside it, and on which threads, its mesh is the same.
                assert!(same_mesh(&m, &reference));
                rounds += 1;
            }
            rounds
        });
        // The other job stops too when this side fails.
        struct Stop<'a>(&'a AtomicBool);
        impl Drop for Stop<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Relaxed);
            }
        }
        let _stop_the_other = Stop(&stopping);
        // The other job is meshing its faces now.
        std::thread::sleep(Duration::from_millis(100));
        for after in [0, 30, 150, 400, 900, 1500] {
            let body = torus();
            let (r, late, _) = stop_after(Duration::from_millis(after), || body.tessellate(0.002));
            let e = r.expect_err("cancelled tessellation");
            assert!(e.to_string().contains("cancelled"), "{e}");
            // A new job right after the stop, as the next evaluation after an edit.
            let (start, took) = small();
            println!("stop after {after} ms: late {late:?}; then a small job started in {start:?}, took {took:?}");
            assert!(late < STOPS_BESIDE_ANOTHER_JOB_WITHIN, "kept working {late:?} after the stop");
            assert!(start < NEW_JOB_STARTS_WITHIN, "a new job waited {start:?} for a worker beside the other one");
        }
        drop(_stop_the_other);
        println!("the other job meshed {} spheres meanwhile", other.join().unwrap());
    });
}

/// Where `truck_meshalgo::cancel::isolated` runs parallel work: under a check on a worker pool
/// of the job's own, without one where it ran before (here, on the calling thread); with the
/// same results either way.
#[test]
fn parallel_steps_under_a_check_run_on_the_jobs_own_workers() {
    use rayon::prelude::*;
    use truck_meshalgo::cancel;
    let step = || {
        let name = std::thread::current().name().map(String::from);
        let sums: Vec<u64> = (0..10_000u64).into_par_iter().map(|i| i * i % 7919).collect();
        (name, sums)
    };
    let (plain_on, plain) = cancel::isolated(step);
    assert_eq!(plain_on.as_deref(), std::thread::current().name());
    let (watched_on, watched) = watch::cancellable(Arc::new(|| false), || cancel::isolated(step));
    assert!(watched_on.is_some_and(|name| name.starts_with("kernel-job-")));
    assert_eq!(plain, watched);
    assert_eq!(plain, (0..10_000u64).map(|i| i * i % 7919).collect::<Vec<_>>());
}

/// Two jobs under checks of their own, each with a parallel step, at the same time: no thread
/// runs pieces of both (counted, not timed, so a loaded machine cannot make it fail). On rayon's
/// shared pool the second job's pieces queue behind the first job's and run on the same workers
/// once those finish a piece, and a worker of one job waiting for its own pieces steals the
/// other's; that is what held up a stop and a new job's start above.
#[test]
fn jobs_under_checks_never_share_workers() {
    use rayon::prelude::*;
    use std::collections::HashSet;
    use std::sync::Mutex;
    use std::thread::ThreadId;
    use truck_meshalgo::cancel;
    let never = || -> Arc<dyn Fn() -> bool + Send + Sync> { Arc::new(|| false) };
    let (first_threads, second_threads) = (Mutex::new(HashSet::<ThreadId>::new()), Mutex::new(HashSet::<ThreadId>::new()));
    let note = |threads: &Mutex<HashSet<ThreadId>>| {
        threads.lock().unwrap_or_else(|e| e.into_inner()).insert(std::thread::current().id());
    };
    let (first_running, second_done) = (AtomicBool::new(false), AtomicBool::new(false));
    std::thread::scope(|s| {
        // The first job keeps every worker of its step busy until the second job is done.
        s.spawn(|| {
            watch::cancellable(never(), || {
                cancel::isolated(|| {
                    (0..1_000_000u32).into_par_iter().with_max_len(1).for_each(|_| {
                        if second_done.load(Ordering::Relaxed) {
                            return;
                        }
                        note(&first_threads);
                        first_running.store(true, Ordering::Relaxed);
                        std::thread::sleep(Duration::from_micros(200));
                    })
                })
            })
        });
        let started = Instant::now();
        while !first_running.load(Ordering::Relaxed) {
            assert!(started.elapsed() < Duration::from_secs(60), "the first job never started");
            std::thread::yield_now();
        }
        // The second job, started while the first one runs.
        watch::cancellable(never(), || {
            cancel::isolated(|| {
                (0..200u32).into_par_iter().with_max_len(1).for_each(|_| {
                    note(&second_threads);
                    std::thread::sleep(Duration::from_micros(200));
                })
            })
        });
        second_done.store(true, Ordering::Relaxed);
    });
    let (first, second) = (first_threads.into_inner().unwrap(), second_threads.into_inner().unwrap());
    println!("first job on {} threads, second on {}", first.len(), second.len());
    assert!(!first.is_empty() && !second.is_empty());
    let shared = first.intersection(&second).count();
    assert_eq!(shared, 0, "{shared} threads ran pieces of both jobs");
}
