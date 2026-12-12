//! CPU/dense GPU EDT benchmark. GPU initialization is timed separately;
//! completed dispatch+transfer and full verification are reported, not VRAM.
use nodes_gpu_compute::{
    Backend, GpuEngine, Tolerance,
    nearest::{
        Grid,
        dense_gpu::{DenseKernel, Options, execute},
    },
};
use std::{sync::atomic::AtomicBool, time::Instant};

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let backend = match args.next().as_deref() {
        Some("--cpu") => None,
        Some("--dx12") => Some(wgpu::Backends::DX12),
        Some("--vulkan") => Some(wgpu::Backends::VULKAN),
        _ => return Err("usage: dense_edt --cpu|--dx12|--vulkan [8..64 ...]".into()),
    };
    let mut resolutions = args
        .map(|s| s.parse::<usize>().map_err(|_| "invalid resolution"))
        .collect::<Result<Vec<_>, _>>()?;
    if resolutions.is_empty() {
        resolutions = vec![16, 32, 64];
    }
    let cancel = AtomicBool::new(false);
    let mut unavailable = false;
    for n in resolutions {
        if !(8..=64).contains(&n) {
            return Err("resolution must be 8..64".into());
        }
        let grid = Grid {
            origin: [0.0; 3],
            spacing: [0.5, 0.75, 1.25],
            dimensions: [n; 3],
        };
        let count = grid.count().map_err(|e| format!("{e:?}"))?;
        let init = Instant::now();
        let mut engine = backend.and_then(|backend| {
            match GpuEngine::new(backend, count, count as u64 * 64 + 64) {
                Ok(engine) => Some(engine),
                Err(error) => {
                    println!("GPU initialization failed: {error:?}; CPU only");
                    unavailable = true;
                    None
                }
            }
        });
        println!(
            "n={n} init_ms={:.3} adapter={:?}",
            init.elapsed().as_secs_f64() * 1000.0,
            engine.as_ref().map(GpuEngine::adapter_info)
        );
        let mut kernel = engine
            .as_mut()
            .map(DenseKernel::new)
            .transpose()
            .map_err(|e| format!("GPU pipeline creation failed: {e:?}"))?;
        let options = Options {
            target: true,
            host_budget_bytes: 32 * 1024 * 1024,
            tolerance: Tolerance {
                absolute: 1e-5,
                relative: 1e-6,
            },
        };
        let center = n / 2;
        for dense in [false, true] {
            let mask: Vec<_> = (0..count)
                .map(|i| {
                    let [x, y, z] = [i % n, (i / n) % n, i / (n * n)];
                    if dense {
                        (x + y + z).is_multiple_of(2)
                    } else {
                        [x, y, z] == [center; 3]
                    }
                })
                .collect();
            for repeat in 0..3 {
                let start = Instant::now();
                let report = execute(grid, &mask, options, kernel.as_mut(), &cancel)
                    .map_err(|e| format!("{e:?}"))?;
                let total = start.elapsed();
                let mut max_error = 0.0_f64;
                let mut square_sum = 0.0_f64;
                for (i, &actual) in report.values.iter().enumerate() {
                    let [x, y, z] = [i % n, (i / n) % n, i / (n * n)];
                    let expected = if dense {
                        if mask[i] { 0.0 } else { 0.5 }
                    } else {
                        let dx = x.abs_diff(center) as f64 * grid.spacing[0];
                        let dy = y.abs_diff(center) as f64 * grid.spacing[1];
                        let dz = z.abs_diff(center) as f64 * grid.spacing[2];
                        dx.hypot(dy).hypot(dz)
                    };
                    let error = (actual - expected).abs();
                    if error > options.tolerance.absolute + options.tolerance.relative * expected
                    {
                        return Err("analytic oracle mismatch".into());
                    }
                    max_error = max_error.max(error);
                    square_sum += error * error;
                }
                println!(
                    "n={n} dense={dense} repeat={repeat} backend={:?} samples={count} cpu_ms={:.3} gpu_ms={:?} verify_ms={:?} total_ms={:.3} checked={} max_abs={max_error:e} rms={:e} logical_host={} logical_gpu={} uploaded={} downloaded={} device_copy={}",
                    report.backend,
                    report.cpu_wall.as_secs_f64() * 1000.0,
                    report.gpu_wall.map(|t| t.as_secs_f64() * 1000.0),
                    report.validation_wall.map(|t| t.as_secs_f64() * 1000.0),
                    total.as_secs_f64() * 1000.0,
                    report.checked_samples,
                    (square_sum / count as f64).sqrt(),
                    report.logical_host_peak_bytes,
                    report.logical_gpu_buffer_bytes,
                    report.completed_upload_bytes,
                    report.completed_download_bytes,
                    report.logical_device_copy_bytes
                );
                if kernel.is_some() && report.backend != Backend::GpuVerified {
                    return Err("requested hardware did not pass full verification".into());
                }
            }
        }
    }
    if unavailable {
        return Err("physical GPU unavailable; only CPU measurements were produced".into());
    }
    Ok(())
}
