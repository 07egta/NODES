//! Narrow inverse-design batch adapter for finite 3D point targets.
//! The existing GPU API supports f32 vector addition, not arbitrary formulas.
//! Approximate residuals are diagnostic only; selection always uses exact
//! f64 input coordinates and CPU distance. This is not a CAD geometry predicate.
use crate::compute::{
    Backend, ComputeError, ComputeMode, MAX_VECTOR_COUNT, Vector, VectorAccelerator, add_vectors,
};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug)]
pub struct TargetScores {
    pub distances: Vec<f64>,
    pub best_index: Option<usize>,
    /// None when the approximate f32 range cannot represent this batch.
    pub approximate_distances: Option<Vec<f64>>,
    pub backend: Option<Backend>,
    pub max_absolute_error: Option<f64>,
}

fn cancelled(stop: &AtomicBool) -> Result<(), ComputeError> {
    if stop.load(Ordering::Relaxed) {
        Err(ComputeError::Cancelled)
    } else {
        Ok(())
    }
}

fn norm(v: [f64; 3]) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}

/// Authoritative CPU-only ranking, without f32 packing, diagnostics or GPU
/// allocation. Also the baseline for transfer-inclusive accelerator benchmarks.
/// A missing backend means no approximate batch was requested.
pub fn score_point_targets_exact(
    candidates: &[[f64; 3]],
    target: [f64; 3],
    stop: &AtomicBool,
) -> Result<TargetScores, ComputeError> {
    cancelled(stop)?;
    if candidates.len() > MAX_VECTOR_COUNT {
        return Err(ComputeError::LimitExceeded);
    }
    if target.iter().any(|v| !v.is_finite()) {
        return Err(ComputeError::NonFiniteInput);
    }
    let mut distances = Vec::with_capacity(candidates.len());
    let mut best_index = None;
    let mut best = f64::INFINITY;
    for (index, point) in candidates.iter().enumerate() {
        if index % 256 == 0 {
            cancelled(stop)?;
        }
        if point.iter().any(|v| !v.is_finite()) {
            return Err(ComputeError::NonFiniteInput);
        }
        let distance = norm(std::array::from_fn(|i| point[i] - target[i]));
        if !distance.is_finite() {
            return Err(ComputeError::NonFiniteResult);
        }
        distances.push(distance);
        if distance < best {
            best = distance;
            best_index = Some(index);
        }
    }
    cancelled(stop)?;
    Ok(TargetScores {
        distances,
        best_index,
        approximate_distances: None,
        backend: None,
        max_absolute_error: None,
    })
}

/// Compute exact ranking plus optional f32 diagnostics using the existing
/// compute API. Invalid f32 conversion/overflow suppresses the approximation,
/// not the exact scores. Cancellation never publishes partial results.
pub fn score_point_targets(
    candidates: &[[f64; 3]],
    target: [f64; 3],
    mode: ComputeMode,
    accelerator: Option<&mut dyn VectorAccelerator>,
    stop: &AtomicBool,
) -> Result<TargetScores, ComputeError> {
    let mut report = score_point_targets_exact(candidates, target, stop)?;
    let target_f32 = target.map(|v| (-v) as f32);
    if !candidates.is_empty() && target_f32.iter().all(|v| v.is_finite()) {
        let mut lhs = Vec::<Vector>::with_capacity(candidates.len());
        for (index, point) in candidates.iter().enumerate() {
            if index % 256 == 0 {
                cancelled(stop)?;
            }
            let packed = point.map(|v| v as f32);
            if packed.iter().any(|v| !v.is_finite()) {
                cancelled(stop)?;
                return Ok(report);
            }
            lhs.push(packed);
        }
        let rhs = vec![target_f32; lhs.len()];
        match add_vectors(&lhs, &rhs, mode, accelerator, stop) {
            Ok(batch) => {
                let mut approximate = Vec::with_capacity(batch.values.len());
                let mut max_error = 0_f64;
                for (index, (residual, exact)) in
                    batch.values.iter().zip(&report.distances).enumerate()
                {
                    if index % 256 == 0 {
                        cancelled(stop)?;
                    }
                    let score = norm(residual.map(f64::from));
                    max_error = max_error.max((score - exact).abs());
                    approximate.push(score);
                }
                report.backend = Some(batch.backend);
                report.max_absolute_error = Some(max_error);
                report.approximate_distances = Some(approximate);
            }
            Err(ComputeError::NonFiniteInput | ComputeError::NonFiniteResult) => {
                // Valid f64 scores with an unrepresentable approximate residual.
            }
            Err(error) => return Err(error),
        }
    }
    cancelled(stop)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compute::AcceleratorFailure;

    struct Invalid;
    impl VectorAccelerator for Invalid {
        fn add(
            &mut self,
            lhs: &[Vector],
            _: &[Vector],
            _: &AtomicBool,
        ) -> Result<Vec<Vector>, AcceleratorFailure> {
            Ok(vec![[f32::NAN, 0., 0.]; lhs.len()])
        }
    }

    #[test]
    fn exact_cpu_ranking_survives_large_world_coordinate_quantization() {
        let target = [1e9, 0., 0.];
        let points = [[1e9 + 2., 0., 0.], [1e9 + 1., 0., 0.], [1e9, 1., 0.]];
        let report = score_point_targets(
            &points,
            target,
            ComputeMode::CpuOnly,
            None,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(report.distances, vec![2., 1., 1.]);
        assert_eq!(report.best_index, Some(1)); // deterministic first tie
        assert_eq!(report.approximate_distances.unwrap(), vec![0., 0., 1.]);
        assert_eq!(report.max_absolute_error, Some(2.));
        assert_eq!(report.backend, Some(Backend::CpuForced));
    }

    #[test]
    fn invalid_accelerator_falls_back_without_changing_exact_result() {
        let points = [[3., 4., 0.], [0., 0., 1.]];
        let report = score_point_targets(
            &points,
            [0.; 3],
            ComputeMode::PreferAccelerator,
            Some(&mut Invalid),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(report.distances, vec![5., 1.]);
        assert_eq!(report.approximate_distances.unwrap(), vec![5., 1.]);
        assert_eq!(report.best_index, Some(1));
        assert_eq!(
            report.backend,
            Some(Backend::CpuFallback(AcceleratorFailure::InvalidOutput))
        );
    }

    #[test]
    fn f32_range_limit_is_not_a_false_f64_failure() {
        let report = score_point_targets(
            &[[1e100, 0., 0.]],
            [0.; 3],
            ComputeMode::PreferAccelerator,
            None,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(report.distances, vec![1e100]);
        assert!(report.backend.is_none());
        assert!(report.approximate_distances.is_none());
        assert_eq!(
            score_point_targets(
                &[[f64::NAN, 0., 0.]],
                [0.; 3],
                ComputeMode::CpuOnly,
                None,
                &AtomicBool::new(false)
            )
            .unwrap_err(),
            ComputeError::NonFiniteInput
        );
        assert_eq!(
            score_point_targets(
                &[],
                [0.; 3],
                ComputeMode::CpuOnly,
                None,
                &AtomicBool::new(true)
            )
            .unwrap_err(),
            ComputeError::Cancelled
        );
    }

    #[test]
    fn pure_cpu_baseline_preserves_order_and_handles_extreme_ranges() {
        let stop = AtomicBool::new(false);
        let points = [[1e100, 0., 0.], [0., 3., 4.], [0., -3., -4.]];
        let exact = score_point_targets_exact(&points, [0.; 3], &stop).unwrap();
        assert_eq!(exact.distances, vec![1e100, 5., 5.]);
        assert_eq!(exact.best_index, Some(1));
        assert!(exact.approximate_distances.is_none());
        assert!(exact.backend.is_none());
        let empty = score_point_targets_exact(&[], [0.; 3], &stop).unwrap();
        assert!(empty.distances.is_empty());
        assert_eq!(empty.best_index, None);
        assert_eq!(
            score_point_targets_exact(&[[f64::MAX, 0., 0.]], [-f64::MAX, 0., 0.], &stop)
                .unwrap_err(),
            ComputeError::NonFiniteResult
        );
        stop.store(true, Ordering::Relaxed);
        assert_eq!(
            score_point_targets_exact(&points, [0.; 3], &stop).unwrap_err(),
            ComputeError::Cancelled
        );
    }

    struct CancelOnDispatch;
    impl VectorAccelerator for CancelOnDispatch {
        fn add(
            &mut self,
            lhs: &[Vector],
            _: &[Vector],
            stop: &AtomicBool,
        ) -> Result<Vec<Vector>, AcceleratorFailure> {
            stop.store(true, Ordering::Relaxed);
            Ok(lhs.to_vec())
        }
    }

    #[test]
    fn cancellation_during_accelerator_dispatch_discards_exact_and_approximate_results() {
        let stop = AtomicBool::new(false);
        assert_eq!(
            score_point_targets(
                &[[1., 2., 3.]],
                [0.; 3],
                ComputeMode::PreferAccelerator,
                Some(&mut CancelOnDispatch),
                &stop
            )
            .unwrap_err(),
            ComputeError::Cancelled
        );
    }

    #[test]
    #[ignore = "requires manual GPU test; records transfer-inclusive wall time"]
    fn target_batch_benchmark() {
        use crate::compute_wgpu::WgpuVectorAccelerator;
        use std::time::Instant;
        let mut accelerator = WgpuVectorAccelerator::default();
        let stop = AtomicBool::new(false);
        let mut verified = 0;
        for count in [1, 64, 4096, 65_536, MAX_VECTOR_COUNT] {
            let points: Vec<_> = (0..count)
                .map(|i| [i as f64 * 0.01, (i % 17) as f64, 0.25])
                .collect();
            let target = [4., 3., 0.];
            for sample in 0..6 {
                let start = Instant::now();
                let cpu = score_point_targets_exact(&points, target, &stop).unwrap();
                let cpu_time = start.elapsed();
                let start = Instant::now();
                let gpu = score_point_targets(
                    &points,
                    target,
                    ComputeMode::PreferAccelerator,
                    Some(&mut accelerator),
                    &stop,
                )
                .unwrap();
                let gpu_time = start.elapsed();
                assert_eq!(cpu.distances, gpu.distances);
                assert_eq!(cpu.best_index, gpu.best_index);
                if gpu.backend == Some(Backend::AcceleratorVerified) {
                    verified += 1;
                }
                eprintln!(
                    "n={count} sample={sample} cold_or_warm={} exact_cpu_us={} verified_gpu_path_us={} backend={:?} max_error={:?} adapter={:?}",
                    if sample == 0 { "first" } else { "repeat" },
                    cpu_time.as_micros(),
                    gpu_time.as_micros(),
                    gpu.backend,
                    gpu.max_absolute_error,
                    accelerator.adapter_info()
                );
            }
        }
        assert!(
            verified > 0,
            "no GPU-verified batches; not hardware acceptance evidence"
        );
    }
}
