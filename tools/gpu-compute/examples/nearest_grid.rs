use nodes_gpu_compute::{
    GpuEngine,
    nearest::{Grid, Limits, Nearest, NearestKernel, Route, Validation, sample_grid},
};
use std::{sync::atomic::AtomicBool, time::Instant};

fn main() {
    let arg = std::env::args().nth(1);
    let backend = match arg.as_deref() {
        Some("--cpu-only") => None,
        Some("--vulkan") => Some(wgpu::Backends::VULKAN),
        Some("--dx12") => Some(wgpu::Backends::DX12),
        None => Some(wgpu::Backends::VULKAN | wgpu::Backends::DX12),
        _ => panic!("use --cpu-only, --vulkan or --dx12"),
    };
    let mut engine = backend.map(|b| {
        let e = GpuEngine::new(b, 32_768, 4 * 1024 * 1024).expect("physical adapter required");
        println!("adapter={:?}", e.adapter_info());
        e
    });
    let mut kernel = engine
        .as_mut()
        .map(|e| NearestKernel::new(e).expect("nearest pipeline"));
    let cancel = AtomicBool::new(false);
    let seeds: Vec<[f64; 3]> = (0..64)
        .map(|i| {
            [
                (i % 4) as f64 * 25.0 + 0.25,
                ((i / 4) % 4) as f64 * 25.0 + 0.5,
                (i / 16) as f64 * 25.0 + 0.75,
            ]
        })
        .collect();
    for nz in [10, 100] {
        let grid = Grid {
            origin: [0.; 3],
            spacing: [1.; 3],
            dimensions: [100, 100, nz],
        };
        let count = grid.count().unwrap();
        let mut cpu: Vec<Nearest> = Vec::with_capacity(count);
        let start = Instant::now();
        sample_grid(
            grid,
            &seeds,
            Limits::default(),
            1e-4,
            Validation::Full,
            None,
            &cancel,
            |_, v, _| {
                cpu.extend_from_slice(v);
                Ok(())
            },
        )
        .unwrap();
        println!(
            "samples={count},cpu_ms={:.3},baseline=brute_force_f64",
            start.elapsed().as_secs_f64() * 1000.
        );
        if let Some(k) = kernel.as_mut() {
            for mode in [Validation::Full, Validation::SampledPreview] {
                let mut mismatch = 0_usize;
                let mut error = 0.0_f64;
                let mut routes = [0_usize; 4];
                let mut uploaded = 0;
                let mut readback = 0;
                let mut gpu_bytes = 0;
                let mut host_bytes = 0;
                let mut offline_seconds = 0.0;
                let start = Instant::now();
                sample_grid(
                    grid,
                    &seeds,
                    Limits::default(),
                    1e-4,
                    mode,
                    Some(&mut *k),
                    &cancel,
                    |offset, values, report| {
                        routes[match report.route {
                            Route::Cpu => 0,
                            Route::CpuFallback(_) => 1,
                            Route::GpuVerified => 2,
                            Route::GpuSampledPreview => 3,
                        }] += 1;
                        uploaded += report.uploaded_bytes;
                        readback += report.readback_bytes;
                        gpu_bytes = gpu_bytes.max(report.logical_gpu_buffer_bytes);
                        host_bytes = host_bytes.max(report.logical_host_scratch_bound);
                        let audit = Instant::now();
                        for (v, expected) in values.iter().zip(&cpu[offset..offset + values.len()])
                        {
                            mismatch += usize::from(v.seed != expected.seed);
                            error = error.max((v.distance - expected.distance).abs());
                        }
                        offline_seconds += audit.elapsed().as_secs_f64();
                        Ok(())
                    },
                )
                .unwrap();
                let elapsed = start.elapsed().as_secs_f64();
                println!(
                    "mode={mode:?},wall_ms={:.3},offline_audit_ms={:.3},routes_cpu_fallback_full_sampled={routes:?},max_distance_error={error},label_mismatches={mismatch},gpu_bytes={gpu_bytes},host_scratch_bound={host_bytes},attempted_upload_bytes={uploaded},attempted_readback_bytes={readback}",
                    (elapsed - offline_seconds).max(0.0) * 1000.,
                    offline_seconds * 1000.
                );
            }
        }
    }
}
