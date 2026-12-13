//! Manual scalar-field benchmark. Measures CPU, fully verified GPU and
//! sampled preview separately; preview accuracy is audited outside the timer.
use nodes_gpu_compute::{Failure, GpuEngine, MAX_COUNT, fields::*};
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

fn run(
    grid: Grid,
    field: Field,
    validation: Validation,
    gpu: Option<&mut GpuEngine>,
) -> Result<(Vec<f64>, GridReport, Duration), Failure> {
    let begin = Instant::now();
    let mut out = Vec::new();
    out.try_reserve_exact(grid.sample_count()?)
        .map_err(|_| Failure::ResourceLimit)?;
    let report = sample_grid(
        grid,
        field,
        GridOptions {
            validation,
            ..Default::default()
        },
        gpu,
        &AtomicBool::new(false),
        |start, values| {
            if start != out.len() {
                return Err(Failure::InvalidOutput);
            }
            out.extend_from_slice(values);
            Ok(())
        },
    )?;
    let elapsed = begin.elapsed();
    Ok((out, report, elapsed))
}

fn audit(
    actual: &[f64],
    reference: &[f64],
    options: GridOptions,
) -> Result<(f64, usize, usize), Failure> {
    if actual.len() != reference.len() {
        return Err(Failure::InvalidOutput);
    }
    let mut max_error = 0.0_f64;
    let mut violations = 0;
    let mut sign_changes = 0;
    for (&a, &b) in actual.iter().zip(reference) {
        let error = (a - b).abs();
        if !a.is_finite() || !b.is_finite() {
            return Err(Failure::InvalidOutput);
        }
        max_error = max_error.max(error);
        if error > options.tolerance.absolute + options.tolerance.relative * b.abs() {
            violations += 1;
        }
        if (a < 0.) != (b < 0.) {
            sign_changes += 1;
        }
    }
    Ok((max_error, violations, sign_changes))
}

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let backend = match args.next().as_deref() {
        None | Some("--cpu") => None,
        Some("--vulkan") => Some(wgpu::Backends::VULKAN),
        Some("--dx12") => Some(wgpu::Backends::DX12),
        _ => {
            return Err(
                "usage: field_grid [--cpu|--vulkan|--dx12] [resolution 8..256] [budget MiB]".into(),
            );
        }
    };
    let resolutions = match args.next() {
        Some(s) => {
            let n: usize = s.parse().map_err(|_| "invalid resolution")?;
            if !(8..=256).contains(&n) {
                return Err("resolution must be 8..256".into());
            }
            vec![n]
        }
        None => vec![32, 64, 128],
    };
    let budget_mib: u64 = match args.next() {
        Some(s) => s.parse().map_err(|_| "invalid budget")?,
        None => 8,
    };
    if args.next().is_some() {
        return Err("too many arguments".into());
    }
    let budget = budget_mib
        .checked_mul(1024 * 1024)
        .ok_or("budget overflow")?;
    let capacity = ((budget.saturating_sub(64) / 64)
        .min(MAX_COUNT as u64)
        .min(65_536)) as usize;
    let init = Instant::now();
    let mut gpu = backend.and_then(|b| match GpuEngine::new(b, capacity, budget) {
        Ok(gpu) => Some(gpu),
        Err(e) => {
            println!("GPU initialization failed: {e:?}; precise CPU only");
            None
        }
    });
    println!(
        "init_ms={:.3} requested_budget_bytes={} adapter={:?}",
        init.elapsed().as_secs_f64() * 1000.,
        budget,
        gpu.as_ref().map(|g| g.adapter_info())
    );
    let missing_gpu = backend.is_some() && gpu.is_none();
    let fields = [
        Field::Primitive {
            kind: Primitive::Sphere,
            center: [0.17, 0.23, 0.41],
            size: 3.73,
        },
        Field::Plane {
            normal: [1., 2., 3.],
            offset: 0.37,
        },
        Field::Blend {
            a: Primitive::Box,
            b: Primitive::Torus,
            sizes: [2.7, 2.1],
            offset: [1.1, 0.3, 0.5],
            kind: Blend::SmoothUnion,
            smoothing: 0.61,
        },
        Field::GradedTpms {
            kind: Tpms::Gyroid,
            cell: 2.3,
            band: [0.17, 0.41],
            size: [10.1, 9.7, 9.3],
            cylinder: true,
        },
        Field::GradedTpms {
            kind: Tpms::Diamond,
            cell: 2.3,
            band: [0.17, 0.41],
            size: [10.1, 9.7, 9.3],
            cylinder: false,
        },
        Field::GradedLattice {
            kind: Lattice::BodyCenteredCubic,
            cell: 2.3,
            radii: [0.15, 0.41],
            z_range: [-5., 5.],
        },
    ];
    let mut full_failures = 0;
    let mut preview_failures = 0;
    for n in resolutions {
        let grid = Grid {
            origin: [-5.13, -4.97, -4.79],
            step: [10.3 / (n - 1) as f64; 3],
            dims: [n; 3],
        };
        for field in fields {
            for repeat in 0..4 {
                let (cpu, cpu_report, cpu_wall) =
                    run(grid, field, Validation::Full, None).map_err(|e| format!("{e:?}"))?;
                if repeat > 0 {
                    println!(
                        "n={n} field={field:?} repeat={repeat} backend=CPU total_ms={:.3} eval_ms={:.3} samples={}",
                        cpu_wall.as_secs_f64() * 1000.,
                        cpu_report.cpu_wall.as_secs_f64() * 1000.,
                        cpu.len()
                    );
                }
                if let Some(engine) = gpu.as_mut() {
                    for validation in [Validation::Full, Validation::Preview] {
                        let (actual, report, elapsed) =
                            run(grid, field, validation, Some(&mut *engine))
                                .map_err(|e| format!("{e:?}"))?;
                        // Offline full audit, deliberately excluded from GPU timing.
                        let (error, violations, sign_changes) =
                            audit(&actual, &cpu, GridOptions::default())
                                .map_err(|e| format!("{e:?}"))?;
                        if validation == Validation::Full
                            && (violations != 0 || sign_changes != 0 || report.fallback_tiles != 0)
                        {
                            full_failures += 1;
                        }
                        if validation == Validation::Preview
                            && (violations != 0 || sign_changes != 0 || report.fallback_tiles != 0)
                        {
                            preview_failures += 1;
                        }
                        if repeat > 0 {
                            println!(
                                "n={n} field={field:?} repeat={repeat} mode={validation:?} total_ms={:.3} cpu_over_total={:.3} gpu_dispatch_ms={:.3} validation_ms={:.3} checked={} audited_max_abs={error:e} violations={violations} sign_changes={sign_changes} verified_tiles={} preview_tiles={} fallback_tiles={} first_fallback={:?} upload_bytes={} download_bytes={} logical_gpu_bytes={}",
                                elapsed.as_secs_f64() * 1000.,
                                cpu_wall.as_secs_f64() / elapsed.as_secs_f64(),
                                report.gpu_wall.as_secs_f64() * 1000.,
                                report.validation_wall.as_secs_f64() * 1000.,
                                report.checked_samples,
                                report.verified_tiles,
                                report.preview_tiles,
                                report.fallback_tiles,
                                report.first_fallback,
                                report.completed_upload_bytes,
                                report.completed_download_bytes,
                                report.logical_gpu_bytes
                            );
                        }
                    }
                }
            }
        }
    }
    if missing_gpu {
        return Err(
            "requested hardware was unavailable or exceeded the budget; CPU measurements only"
                .into(),
        );
    }
    if full_failures != 0 || preview_failures != 0 {
        return Err(format!(
            "hardware acceptance not met: full={full_failures}, preview={preview_failures} runs with fallback or audit violations"
        ));
    }
    Ok(())
}
