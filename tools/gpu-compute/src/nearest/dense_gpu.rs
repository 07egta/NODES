//! Dense voxel-centre EDT preview on the existing GPU engine. The established
//! O(N) f64 CPU EDT is authoritative and always available; the GPU candidate
//! uses direct separable min-convolution, not JFA or exact continuous CAD.
use super::{Grid, voxel::distance_transform};
use crate::{Backend, Failure, GpuEngine, MAX_COUNT, Packed, Tolerance, WORKGROUP, check_cancel};
use std::{
    mem::size_of,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const SHADER: &str = include_str!("dense_gpu.wgsl");
const FAR: f32 = 1e30;
const MAX_COMPARISONS: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub target: bool,
    pub host_budget_bytes: usize,
    pub tolerance: Tolerance,
}

#[derive(Debug)]
pub struct DenseReport {
    pub values: Vec<f64>,
    pub backend: Backend,
    pub cpu_wall: Duration,
    pub gpu_wall: Option<Duration>,
    pub validation_wall: Option<Duration>,
    pub checked_samples: usize,
    pub max_abs_error: Option<f64>,
    pub max_rel_error: Option<f64>,
    /// Logical retained buffers, including unused engine buffers and readback;
    /// not measured VRAM residency (especially on integrated GPUs).
    pub logical_gpu_buffer_bytes: u64,
    pub logical_host_peak_bytes: usize,
    /// Completed explicit transfers; driver staging and internal allocations excluded.
    pub completed_upload_bytes: u64,
    pub completed_download_bytes: u64,
    pub logical_device_copy_bytes: u64,
}

fn cpu_bytes(grid: Grid, count: usize) -> usize {
    let axis = grid.dimensions.into_iter().max().unwrap_or(0);
    count * 2 * size_of::<f64>() + axis * (size_of::<usize>() + size_of::<f64>())
}

fn gpu_plan(
    grid: Grid,
    count: usize,
    capacity: usize,
    host_budget: usize,
) -> Result<(f64, [f32; 3], usize), Failure> {
    // count and axis dimensions were checked by Grid::count (16M and 1024 caps).
    let work = count
        .checked_mul(grid.dimensions.into_iter().sum())
        .ok_or(Failure::ResourceLimit)?;
    let peak = cpu_bytes(grid, count).max(count * (size_of::<f64>() + 2 * size_of::<Packed>()));
    if count > capacity || count > MAX_COUNT || work > MAX_COMPARISONS || peak > host_budget {
        return Err(Failure::ResourceLimit);
    }
    let scale = grid.spacing.into_iter().fold(0.0_f64, f64::max);
    let ratios = grid.spacing.map(|pitch| pitch / scale);
    // Avoid WGSL underflow and poor conditioning. Valid f64 inputs outside this
    // GPU range still use the original CPU reference without changing pitch.
    if ratios.iter().any(|&r| r < 1e-8) {
        return Err(Failure::InvalidInput);
    }
    Ok((scale, ratios.map(|r| (r * r) as f32), peak))
}

pub struct DenseKernel<'a> {
    engine: &'a mut GpuEngine,
    passes: [(wgpu::ComputePipeline, wgpu::BindGroup); 3],
}

impl<'a> DenseKernel<'a> {
    pub fn new(engine: &'a mut GpuEngine) -> Result<Self, Failure> {
        if engine.retired.load(Ordering::Acquire) {
            return Err(Failure::DeviceError);
        }
        let device = &engine.device;
        device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("NODES dense EDT"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let passes = ["along_x", "along_y", "along_z"].map(|entry| {
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("NODES EDT axis"),
                layout: None,
                module: &shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            });
            let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("NODES EDT reused buffers"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: engine.lhs.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: engine.output.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: engine.params.as_entire_binding(),
                    },
                ],
            });
            (pipeline, bindings)
        });
        let validation = pollster::block_on(device.pop_error_scope());
        let allocation = pollster::block_on(device.pop_error_scope());
        if validation.is_some() || allocation.is_some() || engine.retired.load(Ordering::Acquire) {
            return Err(Failure::DeviceError);
        }
        Ok(Self { engine, passes })
    }

    fn dispatch(
        &mut self,
        grid: Grid,
        occupied: &[bool],
        target: bool,
        weights: [f32; 3],
        cancel: &AtomicBool,
    ) -> Result<Vec<Packed>, Failure> {
        check_cancel(cancel)?;
        let count = occupied.len();
        let e = &mut self.engine;
        if e.retired.load(Ordering::Acquire) {
            return Err(Failure::DeviceError);
        }
        let mut input = Vec::<Packed>::new();
        input
            .try_reserve_exact(count)
            .map_err(|_| Failure::ResourceLimit)?;
        for (i, &on) in occupied.iter().enumerate() {
            if i % 4096 == 0 {
                check_cancel(cancel)?;
            }
            input.push([if on == target { 0.0 } else { FAR }, 0.0, 0.0, 0.0]);
        }
        let mut words = [0u32; 16];
        for (i, &n) in grid.dimensions.iter().enumerate() {
            words[i] = n as u32;
            words[4 + i] = weights[i].to_bits();
        }
        words[3] = count as u32;
        check_cancel(cancel)?;
        let size = count as u64 * 16;
        e.queue
            .write_buffer(&e.lhs, 0, bytemuck::cast_slice(&input));
        e.queue
            .write_buffer(&e.params, 0, bytemuck::cast_slice(&words));
        drop(input);
        let mut encoder = e
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        for (axis, (pipeline, bindings)) in self.passes.iter().enumerate() {
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, bindings, &[]);
                pass.dispatch_workgroups((count as u32).div_ceil(WORKGROUP), 1, 1);
            }
            // Each pass sees the complete previous grid, including all axis
            // boundaries. Copy only on-device; no intermediate host transfers.
            if axis < 2 {
                encoder.copy_buffer_to_buffer(&e.output, 0, &e.lhs, 0, size);
            }
        }
        encoder.copy_buffer_to_buffer(&e.output, 0, &e.readback, 0, size);
        e.queue.submit([encoder.finish()]);
        e.readback_packed(count, cancel)
    }
}

fn compare_candidate(
    candidate: &[Packed],
    reference: &[f64],
    scale: f64,
    tolerance: Tolerance,
    cancel: &AtomicBool,
) -> Result<(bool, f64, f64), Failure> {
    if candidate.len() != reference.len() {
        return Err(Failure::InvalidOutput);
    }
    let mut accepted = true;
    let mut max_abs = 0.0_f64;
    let mut max_rel = 0.0_f64;
    for (i, (sample, &expected)) in candidate.iter().zip(reference).enumerate() {
        if i % 4096 == 0 {
            check_cancel(cancel)?;
        }
        let squared = sample[0];
        if !squared.is_finite() || !(0.0..FAR).contains(&squared) || !expected.is_finite() {
            return Err(Failure::InvalidOutput);
        }
        let actual = f64::from(squared).sqrt() * scale;
        if !actual.is_finite() {
            return Err(Failure::InvalidOutput);
        }
        let error = (actual - expected).abs();
        let limit = tolerance.absolute + tolerance.relative * expected;
        // Never change occupied-centre (zero-distance) classification, even
        // if the caller supplied a very loose absolute tolerance.
        accepted &= (actual == 0.0) == (expected == 0.0) && limit.is_finite() && error <= limit;
        max_abs = max_abs.max(error);
        if expected > 0.0 {
            max_rel = max_rel.max(error / expected);
        }
    }
    check_cancel(cancel)?;
    Ok((accepted, max_abs, max_rel))
}

/// Always computes the existing CPU EDT first. A GPU result is returned only
/// after full verification, otherwise the entire CPU field is returned.
/// No targets yields explicit +infinity on CPU. No partial field is returned
/// on cancellation. Do not use rounded GPU distances for exact threshold
/// morphology or continuous-solid predicates.
pub fn execute(
    grid: Grid,
    occupied: &[bool],
    options: Options,
    gpu: Option<&mut DenseKernel<'_>>,
    cancel: &AtomicBool,
) -> Result<DenseReport, Failure> {
    check_cancel(cancel)?;
    let Tolerance { absolute, relative } = options.tolerance;
    if !absolute.is_finite() || !relative.is_finite() || absolute < 0.0 || relative < 0.0 {
        return Err(Failure::InvalidInput);
    }
    let count = grid.count()?;
    let begin = Instant::now();
    let values = distance_transform(
        grid,
        occupied,
        options.target,
        options.host_budget_bytes,
        cancel,
    )?;
    let mut report = DenseReport {
        values,
        backend: Backend::Cpu,
        cpu_wall: begin.elapsed(),
        gpu_wall: None,
        validation_wall: None,
        checked_samples: 0,
        max_abs_error: None,
        max_rel_error: None,
        logical_gpu_buffer_bytes: 0,
        logical_host_peak_bytes: cpu_bytes(grid, count),
        completed_upload_bytes: 0,
        completed_download_bytes: 0,
        logical_device_copy_bytes: 0,
    };
    let Some(kernel) = gpu else {
        return Ok(report);
    };
    report.logical_gpu_buffer_bytes = kernel.engine.logical_buffer_bytes();
    if report.values[0].is_infinite() {
        return Ok(report);
    }
    let (scale, weights, peak) = match gpu_plan(
        grid,
        count,
        kernel.engine.capacity,
        options.host_budget_bytes,
    ) {
        Ok(plan) => plan,
        Err(reason) => {
            report.backend = Backend::CpuFallback(reason);
            return Ok(report);
        }
    };
    report.logical_host_peak_bytes = peak;
    let begin = Instant::now();
    let candidate = kernel.dispatch(grid, occupied, options.target, weights, cancel);
    report.gpu_wall = Some(begin.elapsed());
    check_cancel(cancel)?;
    let candidate = match candidate {
        Ok(values) => values,
        Err(Failure::Cancelled) => return Err(Failure::Cancelled),
        Err(reason) => {
            report.backend = Backend::CpuFallback(reason);
            return Ok(report);
        }
    };
    report.completed_upload_bytes = count as u64 * 16 + 64;
    report.completed_download_bytes = count as u64 * 16;
    report.logical_device_copy_bytes = count as u64 * 16 * 2;
    let begin = Instant::now();
    let verified = compare_candidate(
        &candidate,
        &report.values,
        scale,
        options.tolerance,
        cancel,
    );
    report.validation_wall = Some(begin.elapsed());
    match verified {
        Ok((accepted, abs, rel)) => {
            report.checked_samples = count;
            report.max_abs_error = Some(abs);
            report.max_rel_error = Some(rel);
            if accepted {
                for (i, (dst, src)) in report.values.iter_mut().zip(candidate).enumerate() {
                    if i % 4096 == 0 {
                        check_cancel(cancel)?;
                    }
                    *dst = f64::from(src[0]).sqrt() * scale;
                }
                report.backend = Backend::GpuVerified;
            } else {
                report.backend = Backend::CpuFallback(Failure::InvalidOutput);
            }
        }
        Err(Failure::Cancelled) => return Err(Failure::Cancelled),
        Err(reason) => report.backend = Backend::CpuFallback(reason),
    }
    check_cancel(cancel)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPTIONS: Options = Options {
        target: true,
        host_budget_bytes: 32 * 1024 * 1024,
        tolerance: Tolerance {
            absolute: 1e-5,
            relative: 1e-6,
        },
    };

    fn grid() -> Grid {
        Grid {
            origin: [1e8, -1e8, 12.0],
            spacing: [0.5, 0.75, 1.25],
            dimensions: [7, 5, 3],
        }
    }

    #[test]
    fn shader_validates_without_device() {
        let module = naga::front::wgsl::parse_str(SHADER).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
        assert_eq!(module.entry_points.len(), 3);
    }

    #[test]
    fn cpu_fallback_uses_original_edt_and_absence() {
        let grid = grid();
        let cancel = AtomicBool::new(false);
        let mut mask = vec![false; grid.count().unwrap()];
        mask[0] = true;
        let report = execute(grid, &mask, OPTIONS, None, &cancel).unwrap();
        assert_eq!(report.backend, Backend::Cpu);
        assert_eq!(report.values[0], 0.0);
        assert_eq!(report.values[1], 0.5);
        assert_eq!(report.values[7], 0.75);
        assert_eq!(report.values[35], 1.25);
        assert!((report.values[104] - 3.0_f64.hypot(3.0).hypot(2.5)).abs() < 1e-12);
        assert!(report.gpu_wall.is_none());
        mask.fill(false);
        let report = execute(grid, &mask, OPTIONS, None, &cancel).unwrap();
        assert!(report.values.iter().all(|v| *v == f64::INFINITY));
        let stopped = AtomicBool::new(true);
        assert!(matches!(
            execute(grid, &mask, OPTIONS, None, &stopped),
            Err(Failure::Cancelled)
        ));
    }

    #[test]
    fn bounds_and_zero_classification_are_not_silent() {
        let g = grid();
        let n = g.count().unwrap();
        assert!(gpu_plan(g, n, n, OPTIONS.host_budget_bytes).is_ok());
        assert!(matches!(gpu_plan(g, n, n - 1, usize::MAX), Err(Failure::ResourceLimit)));
        assert!(matches!(gpu_plan(g, n, n, 1), Err(Failure::ResourceLimit)));
        let cancel = AtomicBool::new(false);
        let valid = [[4.0, 0.0, 0.0, 0.0]];
        assert_eq!(
            compare_candidate(&valid, &[2.0], 1.0, OPTIONS.tolerance, &cancel),
            Ok((true, 0.0, 0.0))
        );
        let loose = Tolerance { absolute: 100.0, relative: 1.0 };
        assert!(!compare_candidate(&valid, &[0.0], 1.0, loose, &cancel).unwrap().0);
        assert!(matches!(
            compare_candidate(&[[f32::NAN; 4]], &[0.0], 1.0, loose, &cancel),
            Err(Failure::InvalidOutput)
        ));
    }

    #[test]
    #[ignore = "requires real DX12 or Vulkan GPU"]
    fn hardware_dense_and_sparse_match_f64_reference() {
        let cancel = AtomicBool::new(false);
        let grid = grid();
        let n = grid.count().unwrap();
        let mut engine = GpuEngine::new(
            wgpu::Backends::DX12 | wgpu::Backends::VULKAN,
            n,
            64 * n as u64 + 64,
        )
        .unwrap();
        let mut kernel = DenseKernel::new(&mut engine).unwrap();
        for divisor in [2, 11, 103] {
            let mask: Vec<bool> = (0..n).map(|i| i % divisor == 0).collect();
            for target in [true, false] {
                let options = Options { target, ..OPTIONS };
                let report = execute(grid, &mask, options, Some(&mut kernel), &cancel).unwrap();
                assert_eq!(report.backend, Backend::GpuVerified, "{report:?}");
                assert_eq!(report.checked_samples, n);
                assert_eq!(report.completed_download_bytes, 16 * n as u64);
            }
        }
    }
}
