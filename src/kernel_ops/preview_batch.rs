//! Execution management for independent B-rep display/STL mesh construction.
//! Keep the existing exact geometry and canonical mesh APIs; do not change LOD,
//! triangulation, shared boundaries, export semantics or the graph evaluator.
use crate::kernel_bridge::{R, STOPPED, Stop, stopped};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc::{self, RecvTimeoutError},
};
use std::time::Duration;

const CANCEL_POLL: Duration = Duration::from_millis(2);

fn one<T>(what: &str, job: impl FnOnce() -> R<T>) -> R<T> {
    catch_unwind(AssertUnwindSafe(job))
        .unwrap_or_else(|_| Err(format!("{what}: 計算中に内部エラーが起きました。")))
}

fn serial<T>(
    count: usize,
    what: &str,
    stop: Stop,
    job: &impl Fn(usize, Stop<'_>) -> R<T>,
) -> R<Vec<T>> {
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        stopped(stop)?;
        let result = one(what, || job(index, stop));
        stopped(stop)?;
        out.push(result?);
    }
    stopped(stop)?;
    Ok(out)
}

/// Claim independent shapes dynamically in input order, but publish only a
/// complete, ordered batch. A fast worker need not wait for the slowest shape
/// in a fixed-size chunk. The result queue has at most one slot per worker.
///
/// The original Stop is not Sync: only the caller polls it. A mirrored flag
/// permits cancellation between kernel stages even while the caller is
/// waiting for a result. A native call that cannot poll still has to return
/// before this scoped dispatcher can exit.
pub(super) fn run<T: Send>(
    count: usize,
    max_workers: usize,
    what: &str,
    stop: Stop,
    job: impl Fn(usize, Stop<'_>) -> R<T> + Sync,
) -> R<Vec<T>> {
    stopped(stop)?;
    let workers = max_workers.clamp(1, 8).min(count);
    if workers <= 1 {
        return serial(count, what, stop, &job);
    }

    let next = AtomicUsize::new(0);
    let first_failed = AtomicUsize::new(count);
    let cancelled = AtomicBool::new(false);
    let mut slots: Vec<Option<R<T>>> = std::iter::repeat_with(|| None).take(count).collect();

    std::thread::scope(|scope| {
        let (sender, receiver) = mpsc::sync_channel(workers);
        let mut launched = 0;
        for _ in 0..workers {
            let sender = sender.clone();
            let (next, first_failed, cancelled, job) = (&next, &first_failed, &cancelled, &job);
            let worker = move || {
                let stop = || cancelled.load(Ordering::Acquire);
                loop {
                    if stop() {
                        break;
                    }
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    if index >= first_failed.load(Ordering::Acquire) || stop() {
                        break;
                    }
                    let result = one(what, || job(index, &stop));
                    if stop() {
                        break;
                    }
                    if result.is_err() {
                        // Every smaller index has already been claimed. Let
                        // those jobs finish so error selection remains stable.
                        first_failed.fetch_min(index, Ordering::AcqRel);
                    }
                    if sender.send((index, result)).is_err() {
                        break;
                    }
                }
            };
            if std::thread::Builder::new()
                .name("nodes-preview-shape".into())
                .spawn_scoped(scope, worker)
                .is_err()
            {
                break;
            }
            launched += 1;
        }
        drop(sender);
        if launched == 0 {
            return serial(count, what, stop, &job);
        }

        loop {
            if !cancelled.load(Ordering::Acquire) && stop() {
                cancelled.store(true, Ordering::Release);
                // Release previously completed obsolete meshes on this worker,
                // rather than retaining them until the last native call returns.
                slots.iter_mut().for_each(|slot| *slot = None);
            }
            match receiver.recv_timeout(CANCEL_POLL) {
                Ok((index, result)) => {
                    if !cancelled.load(Ordering::Acquire) {
                        slots[index] = Some(result);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        if cancelled.load(Ordering::Acquire) {
            return Err(STOPPED.into());
        }
        stopped(stop)?;
        // Any skipped suffix follows an actual error. Iterating in input
        // order preserves the first error and never emits a partial batch.
        slots
            .into_iter()
            .map(|slot| slot.unwrap_or_else(|| Err(format!("{what}: 計算結果がありません。"))))
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::time::Instant;

    #[test]
    fn ordered_results_and_exactly_once_claims() {
        let counts: Vec<_> = (0..73).map(|_| AtomicUsize::new(0)).collect();
        let out = run(73, 4, "test", &|| false, |index, _| {
            counts[index].fetch_add(1, Ordering::Relaxed);
            Ok(index * 3)
        })
        .unwrap();
        assert_eq!(out, (0..73).map(|index| index * 3).collect::<Vec<_>>());
        assert!(counts.iter().all(|n| n.load(Ordering::Relaxed) == 1));
    }

    #[test]
    fn cancellation_is_polled_on_caller_and_shared_with_active_jobs() {
        let started = AtomicUsize::new(0);
        let stopped_jobs = AtomicUsize::new(0);
        // Cell is deliberately !Sync. The dispatcher must not call this
        // predicate from a worker. The deadline prevents a hanging regression.
        let polls = Cell::new(0);
        let stop = || {
            polls.set(polls.get() + 1);
            started.load(Ordering::Acquire) > 0
        };
        let result = run(100, 4, "test", &stop, |_, stop| {
            started.fetch_add(1, Ordering::Release);
            let deadline = Instant::now() + Duration::from_secs(2);
            while !stop() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(stop(), "active job did not observe cancellation");
            stopped_jobs.fetch_add(1, Ordering::Relaxed);
            Err::<usize, _>(STOPPED.into())
        });
        assert_eq!(result.unwrap_err(), STOPPED);
        assert!(polls.get() > 1);
        let n = started.load(Ordering::Relaxed);
        assert!((1..=4).contains(&n), "cancelled batch began {n} jobs");
        assert_eq!(stopped_jobs.load(Ordering::Relaxed), n);
    }

    #[test]
    fn a_slow_shape_does_not_block_the_next_chunk() {
        let later = AtomicBool::new(false);
        let out = run(6, 2, "test", &|| false, |index, _| {
            if index == 0 {
                let deadline = Instant::now() + Duration::from_secs(2);
                while !later.load(Ordering::Acquire) && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(1));
                }
                assert!(later.load(Ordering::Acquire), "fixed batch barrier");
            }
            if index == 4 {
                later.store(true, Ordering::Release);
            }
            Ok(index)
        })
        .unwrap();
        assert_eq!(out, vec![0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn failure_is_in_input_order_not_completion_order() {
        let out = run(20, 4, "test", &|| false, |index, _| match index {
            0 => {
                std::thread::sleep(Duration::from_millis(10));
                Err("first".to_string())
            }
            1 => Err("second".to_string()),
            _ => Ok(index),
        });
        assert_eq!(out.unwrap_err(), "first");
    }

    #[test]
    fn no_work_if_already_cancelled_and_no_final_stale_result() {
        assert_eq!(
            run(4, 4, "test", &|| true, |_, _| -> R<()> {
                panic!("cancelled batch must not start")
            })
            .unwrap_err(),
            STOPPED
        );
        let obsolete = AtomicBool::new(false);
        let result = run(
            1,
            1,
            "test",
            &|| obsolete.load(Ordering::Relaxed),
            |_, _| {
                obsolete.store(true, Ordering::Relaxed);
                Ok(1)
            },
        );
        assert_eq!(result.unwrap_err(), STOPPED);
    }

    #[test]
    fn panic_is_reported_without_publishing_a_partial_batch() {
        let result = run(8, 4, "test", &|| false, |index, _| {
            assert_ne!(index, 2);
            Ok(index)
        });
        assert!(result.unwrap_err().contains("内部エラー"));
    }

    #[test]
    fn empty_and_single_worker_batches_preserve_order() {
        assert!(
            run(0, 8, "test", &|| false, |_, _| -> R<usize> {
                panic!("empty batch must not start")
            })
            .unwrap()
            .is_empty()
        );
        assert_eq!(
            run(5, 1, "test", &|| false, |index, _| Ok(index)).unwrap(),
            vec![0, 1, 2, 3, 4]
        );
    }

    #[test]
    fn real_brep_meshes_match_the_serial_canonical_api() {
        use crate::kernel_bridge as kb;
        use crate::kernel_ops::{matrix, transformed_copies};
        use solidcraft_kernel as sk;

        let base = kb::sphere([0., 0., 0.], 10., &|| false).unwrap();
        let mats: Vec<_> = (1..=4)
            .map(|i| {
                matrix(
                    [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
                    [25. * f64::from(i), 0., 0.],
                )
            })
            .collect();
        let expected: Vec<_> = mats
            .iter()
            .map(|m| {
                let body = sk::transform_matrix(base.body(), *m).unwrap();
                kb::BrepValue::new(body, &|| false).unwrap()
            })
            .collect();
        let actual = transformed_copies(&base, &mats, "test", &|| false).unwrap();
        for (a, b) in actual.iter().zip(&expected) {
            assert_eq!(a.preview(), b.preview());
            assert_eq!(a.is_closed(), b.is_closed());
            assert_eq!(a.native_is_closed(), b.native_is_closed());
        }
        assert_eq!(actual.len(), expected.len());
    }

    // The dispatcher can also run an existing NURBS preview API without
    // changing the sampled geometry. This exercises the helper only; the
    // general NURBS evaluator is deliberately not rewired by this PR.
    #[test]
    fn nurbs_preview_job_keeps_the_existing_mesh() {
        use crate::surface_kernel::{NurbsSurface, Surface, SurfaceValue};
        let points = (0..3)
            .flat_map(|u| {
                (0..3).map(move |v| {
                    let (u, v) = (f64::from(u), f64::from(v));
                    [u, v, u * v * 0.25]
                })
            })
            .collect();
        let knots = vec![0., 0., 0., 1., 1., 1.];
        let geometry = Surface::nurbs(
            NurbsSurface::new(3, 3, 2, 2, knots.clone(), knots, points, vec![1.; 9])
                .unwrap(),
        );
        let expected = SurfaceValue::new(geometry.clone(), &|| false).unwrap();
        let actual = run(8, 4, "test", &|| false, |_, stop| {
            SurfaceValue::new(geometry.clone(), stop)
        })
        .unwrap();
        assert!(actual.iter().all(|s| s.preview() == expected.preview()));
    }

    /// Real smooth-loft B-rep batch; retain all canonical meshes and compare
    /// their exact output against the old fixed-chunk dispatcher. No timing
    /// thresholds: record the environment and compare multiple runs manually.
    #[test]
    #[ignore = "manual release geometry benchmark"]
    fn benchmark_preview_brep_loft_batch() {
        use crate::curve_geometry::CurveGeometry;
        use crate::kernel_bridge as kb;
        use crate::kernel_ops::{matrix, transformed_copies, workers};
        use solidcraft_kernel as sk;

        let circle = |z, r| {
            let geometry = CurveGeometry::circle([0., 0., z], [0., 0., 1.], r).unwrap();
            kb::curve_value(geometry, &|| false).unwrap()
        };
        let (a, b, c) = (circle(0., 20.), circle(40., 30.), circle(80., 15.));
        let base = kb::loft(&[&a, &b, &c], true, &|| false).unwrap();
        let mats: Vec<_> = (1..=64)
            .map(|i| {
                matrix(
                    [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
                    [80. * f64::from(i), 0., 0.],
                )
            })
            .collect();
        let start = Instant::now();
        let mut old = Vec::new();
        for batch in mats.chunks(workers()) {
            old.extend(std::thread::scope(|scope| {
                batch
                    .iter()
                    .map(|m| {
                        let base = &base;
                        scope.spawn(move || {
                            let body = sk::transform_matrix(base.body(), *m).unwrap();
                            kb::BrepValue::new(body, &|| false).unwrap()
                        })
                    })
                    .collect::<Vec<_>>()
                    .into_iter()
                    .map(|handle| handle.join().unwrap())
                    .collect::<Vec<_>>()
            }));
        }
        let fixed_ms = start.elapsed().as_secs_f64() * 1000.;
        let start = Instant::now();
        let new = transformed_copies(&base, &mats, "bench", &|| false).unwrap();
        let dynamic_ms = start.elapsed().as_secs_f64() * 1000.;
        assert_eq!(old.len(), new.len());
        for (a, b) in old.iter().zip(&new) {
            assert_eq!(a.preview(), b.preview());
            assert_eq!(a.is_closed(), b.is_closed());
        }
        let triangles: usize = new.iter().map(|b| b.preview().triangles.len()).sum();
        eprintln!(
            "shapes={}, workers={}, triangles={triangles}, fixed_ms={fixed_ms:.3}, dynamic_ms={dynamic_ms:.3}",
            new.len(),
            workers(),
        );
    }

    /// Manual measurement on the same hardware/build. This isolates dispatch
    /// cost and skew; it is not viewport FPS or native kernel performance.
    #[test]
    #[ignore = "manual comparison of fixed chunks and dynamic preview scheduling"]
    fn benchmark_preview_dispatch() {
        let count = 64;
        let workers = 4;
        let task = |index: usize| {
            // One expensive shape per old batch, the others are short.
            let duration = if index.is_multiple_of(workers) { 8 } else { 1 };
            std::thread::sleep(Duration::from_millis(duration));
            index
        };
        let start = Instant::now();
        let mut old = Vec::new();
        for batch in (0..count).collect::<Vec<_>>().chunks(workers) {
            old.extend(std::thread::scope(|scope| {
                batch
                    .iter()
                    .map(|&index| scope.spawn(move || task(index)))
                    .collect::<Vec<_>>()
                    .into_iter()
                    .map(|handle| handle.join().unwrap())
                    .collect::<Vec<_>>()
            }));
        }
        let fixed_ms = start.elapsed().as_secs_f64() * 1000.;
        let start = Instant::now();
        let dynamic = run(count, workers, "bench", &|| false, |index, _| {
            Ok(task(index))
        })
        .unwrap();
        let dynamic_ms = start.elapsed().as_secs_f64() * 1000.;
        assert_eq!(old, dynamic);
        eprintln!("fixed_chunks_ms={fixed_ms:.3}, dynamic_ms={dynamic_ms:.3}");
    }
}
