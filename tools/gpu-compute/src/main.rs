//! Manual hardware benchmark. No GUI, no CUDA, no Python.
use nodes_gpu_compute::{Backend, GpuEngine, MAX_COUNT, Operation, Packed, Tolerance, execute};
use std::{sync::atomic::AtomicBool, time::Instant};

fn main() -> Result<(), String> {
    let backend = match std::env::args().nth(1).as_deref() {
        None => Some(wgpu::Backends::VULKAN | wgpu::Backends::DX12),
        Some("--vulkan") => Some(wgpu::Backends::VULKAN),
        Some("--dx12") => Some(wgpu::Backends::DX12),
        Some("--cpu") => None,
        _ => return Err("usage: nodes-gpu-compute [--vulkan|--dx12|--cpu]".into()),
    };
    let start = Instant::now();
    let mut gpu =
        backend.and_then(
            |backend| match GpuEngine::new(backend, MAX_COUNT, 32 * 1024 * 1024) {
                Ok(gpu) => {
                    println!(
                        "adapter={:?} logical_gpu_buffer_bytes={}",
                        gpu.adapter_info(),
                        gpu.logical_buffer_bytes()
                    );
                    Some(gpu)
                }
                Err(error) => {
                    println!("GPU initialization failed: {error:?}; CPU only");
                    None
                }
            },
        );
    println!("init_wall_ms={:.3}", start.elapsed().as_secs_f64() * 1000.);
    let cancel = AtomicBool::new(false);
    let tolerance = Tolerance {
        absolute: 2e-4,
        relative: 1e-5,
    };
    let operations = [
        Operation::Add,
        Operation::Affine([[0., -1., 0., 3.], [1., 0., 0., -2.], [0., 0., 1., 4.]]),
        Operation::Distance,
        Operation::NormalFromEdges,
        Operation::SphereSdf,
    ];
    let mut failures = 0;
    for count in [1, 63, 64, 65, 4096, 65536, MAX_COUNT] {
        let a: Vec<Packed> = (0..count)
            .map(|i| {
                let x = (i % 997) as f32 * 0.1;
                [x, x.sin(), x.cos(), 0.]
            })
            .collect();
        let b: Vec<Packed> = (0..count)
            .map(|i| {
                let x = (i % 101) as f32 * 0.2;
                [x.cos(), x, x.sin(), 2.]
            })
            .collect();
        for op in operations {
            let mut verified = 0;
            for repeat in 0..6 {
                let start = Instant::now();
                let report = execute(op, &a, &b, tolerance, gpu.as_mut(), &cancel)
                    .map_err(|e| format!("{e:?}"))?;
                let end_to_end = start.elapsed();
                if report.backend == Backend::GpuVerified {
                    verified += 1;
                } else if gpu.is_some() {
                    failures += 1;
                }
                if repeat == 0 {
                    continue;
                } // warm-up not part of the five recorded samples
                println!(
                    "op={op:?} n={count} repeat={repeat} backend={:?} cpu_ms={:.6} gpu_ms={:?} verification_ms={:?} verified_end_to_end_ms={:.6} max_abs_error={:?} upload_bytes={} download_bytes={} logical_gpu_bytes={}",
                    report.backend,
                    report.cpu_wall.as_secs_f64() * 1000.,
                    report.gpu_wall.map(|d| d.as_secs_f64() * 1000.),
                    report.validation_wall.map(|d| d.as_secs_f64() * 1000.),
                    end_to_end.as_secs_f64() * 1000.,
                    report.max_abs_error,
                    if report.gpu_wall.is_some() {
                        32 * count + 64
                    } else {
                        0
                    },
                    if report.gpu_wall.is_some() {
                        16 * count
                    } else {
                        0
                    },
                    report.gpu_buffer_bytes
                );
            }
            println!("op={op:?} n={count} verified_including_warmup={verified}/6");
        }
    }
    if failures != 0 {
        return Err(format!(
            "{failures} GPU attempts fell back; not hardware acceptance evidence"
        ));
    }
    if gpu.is_none() {
        println!("No hardware GPU results; CPU run only.");
    }
    Ok(())
}
