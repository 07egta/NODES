//! Manual benchmark shared by baseline and candidate. No timing assertions.
use nodes::compute::{Backend, ComputeMode, Vector, VectorResult, add_vectors};
use nodes::compute_wgpu::WgpuVectorAccelerator;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

fn timed(
    lhs: &[Vector],
    rhs: &[Vector],
    gpu: Option<&mut WgpuVectorAccelerator>,
    cancel: &AtomicBool,
) -> (Duration, VectorResult) {
    let mode = if gpu.is_some() {
        ComputeMode::PreferAccelerator
    } else {
        ComputeMode::CpuOnly
    };
    let start = Instant::now();
    let result = add_vectors(
        lhs,
        rhs,
        mode,
        gpu.map(|gpu| gpu as &mut dyn nodes::compute::VectorAccelerator),
        cancel,
    )
    .unwrap();
    (start.elapsed(), result)
}

fn report(phase: &str, size: usize, sample: usize, elapsed: Duration, result: &VectorResult) {
    println!(
        "{phase},{size},{sample},{},{:?}",
        elapsed.as_nanos(),
        result.backend
    );
}

fn fixture(size: usize) -> (Vec<Vector>, Vec<Vector>) {
    (
        (0..size).map(|i| [i as f32, 0.25, -3.0]).collect(),
        vec![[2.0, 0.75, 5.0]; size],
    )
}

#[test]
#[ignore = "manual release benchmark; GPU rows require a compute-capable GL adapter"]
fn compute_vector_wall_times() {
    let cancel = AtomicBool::new(false);
    println!("phase,elements,sample,wall_ns,actual_backend");
    for size in [64, 4096, 262_144] {
        let (lhs, rhs) = fixture(size);
        let (_, reference) = timed(&lhs, &rhs, None, &cancel);
        for i in 0..7 {
            let (elapsed, result) = timed(&lhs, &rhs, None, &cancel);
            report("cpu", size, i, elapsed, &result);
            assert_eq!(result.values, reference.values);
        }

        let mut supported = true;
        for i in 0..3 {
            let mut gpu = WgpuVectorAccelerator::default();
            let (elapsed, result) = timed(&lhs, &rhs, Some(&mut gpu), &cancel);
            report("gpu_cold", size, i, elapsed, &result);
            assert_eq!(result.values, reference.values);
            eprintln!("adapter: {:?}", gpu.adapter_info());
            if result.backend != Backend::AcceleratorVerified {
                supported = false;
                break;
            }
        }
        if !supported {
            continue;
        }

        let mut gpu = WgpuVectorAccelerator::default();
        let (_, warmup) = timed(&lhs, &rhs, Some(&mut gpu), &cancel);
        assert_eq!(warmup.values, reference.values);
        if warmup.backend != Backend::AcceleratorVerified {
            eprintln!("warmup fallback: {:?}", warmup.backend);
            continue;
        }
        for i in 0..7 {
            if i % 2 == 0 {
                let (elapsed, result) = timed(&lhs, &rhs, None, &cancel);
                report("cpu_paired", size, i, elapsed, &result);
                assert_eq!(result.values, reference.values);
            }
            let (elapsed, result) = timed(&lhs, &rhs, Some(&mut gpu), &cancel);
            report("gpu_warm", size, i, elapsed, &result);
            assert_eq!(result.values, reference.values);
            if i % 2 != 0 {
                let (elapsed, result) = timed(&lhs, &rhs, None, &cancel);
                report("cpu_paired", size, i, elapsed, &result);
                assert_eq!(result.values, reference.values);
            }
            if result.backend != Backend::AcceleratorVerified {
                break;
            }
        }
    }

    let mut gpu = WgpuVectorAccelerator::default();
    for (i, size) in [65, 1, 127, 4097, 64, 4097, 65].into_iter().enumerate() {
        let (lhs, rhs) = fixture(size);
        let (_, reference) = timed(&lhs, &rhs, None, &cancel);
        let (elapsed, result) = timed(&lhs, &rhs, Some(&mut gpu), &cancel);
        report("gpu_mixed", size, i, elapsed, &result);
        assert_eq!(result.values, reference.values);
        if result.backend != Backend::AcceleratorVerified {
            break;
        }
    }
}
