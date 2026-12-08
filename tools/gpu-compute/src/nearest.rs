//! Sampled nearest-seed labels and distances for previews, not CAD Voronoi cells.
//! Reuses the experimental engine's device, buffers, deadline and retirement flag.

use super::{Failure, GpuEngine, Packed, WAIT, WORKGROUP, check_cancel};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

pub mod voxel;

const SHADER: &str = include_str!("nearest.wgsl");
const MAX_SEEDS: usize = 4096;
const MAX_SAMPLES: usize = 16 * 1024 * 1024;
const MAX_PAIRS: usize = 256 * 1024 * 1024;
const TILE_PAIRS: usize = 2 * 1024 * 1024;
// Upper bound on this module's logical host tile scratch (query, packed query,
// readback, accepted output, and extra room). Caller input/output and driver
// staging/allocator overhead are not included.
const HOST_BYTES_PER_SAMPLE: usize = 96;
const LOCAL_LIMIT: f64 = 1e15;

pub type Point = [f64; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nearest {
    pub seed: u32,
    pub distance: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Grid {
    /// First sample, in model units. No implicit half-cell shift.
    pub origin: Point,
    pub spacing: Point,
    pub dimensions: [usize; 3],
}

impl Grid {
    pub fn count(self) -> Result<usize, Failure> {
        let mut count = 1_usize;
        for i in 0..3 {
            let n = self.dimensions[i];
            let o = self.origin[i];
            let s = self.spacing[i];
            if n == 0 || n > 1024 || !o.is_finite() || !s.is_finite() || s <= 0.0 {
                return Err(Failure::InvalidInput);
            }
            let end = o + s * (n - 1) as f64;
            if !end.is_finite() || (n > 1 && (o + s <= o || end <= o + s * (n - 2) as f64)) {
                return Err(Failure::InvalidInput);
            }
            count = count.checked_mul(n).ok_or(Failure::ResourceLimit)?;
        }
        if count > MAX_SAMPLES {
            return Err(Failure::ResourceLimit);
        }
        Ok(count)
    }

    fn point(self, i: usize) -> Point {
        let [nx, ny, _] = self.dimensions;
        let ix = [i % nx, (i / nx) % ny, i / (nx * ny)];
        std::array::from_fn(|j| self.origin[j] + self.spacing[j] * ix[j] as f64)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub tile_samples: usize,
    /// Logical scratch cap; excludes caller storage and the existing GPU engine.
    pub host_scratch_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            tile_samples: 32_768,
            host_scratch_bytes: 8 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Validation {
    /// Compare every label and distance with an independent f64 search.
    Full,
    /// Check at most 33 samples per tile. Unchecked labels may be wrong.
    SampledPreview,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Cpu,
    CpuFallback(Failure),
    GpuVerified,
    GpuSampledPreview,
}

#[derive(Clone, Debug)]
pub struct TileReport {
    pub route: Route,
    pub checked: usize,
    pub max_checked_distance_error: Option<f64>,
    pub gpu_wall: Option<Duration>,
    pub validation_wall: Duration,
    pub cpu_wall: Duration,
    pub logical_gpu_buffer_bytes: u64,
    /// Explicit transfers including uniform; excludes driver overhead.
    pub uploaded_bytes: u64,
    pub readback_bytes: u64,
    pub logical_host_scratch_bound: usize,
}

fn plan(count: usize, seeds: usize, limits: Limits) -> Result<usize, Failure> {
    if seeds == 0 || seeds > MAX_SEEDS || limits.tile_samples == 0 {
        return Err(Failure::InvalidInput);
    }
    if count > MAX_SAMPLES || count.checked_mul(seeds).ok_or(Failure::ResourceLimit)? > MAX_PAIRS {
        return Err(Failure::ResourceLimit);
    }
    let seed_bytes = seeds * 16;
    let remaining = limits
        .host_scratch_bytes
        .checked_sub(seed_bytes)
        .ok_or(Failure::ResourceLimit)?;
    let tile = limits
        .tile_samples
        .min(super::MAX_COUNT)
        .min(remaining / HOST_BYTES_PER_SAMPLE)
        .min(TILE_PAIRS / seeds);
    if tile == 0 {
        return Err(Failure::ResourceLimit);
    }
    Ok(tile)
}

fn finite(p: Point) -> bool {
    p.iter().all(|v| v.is_finite())
}

fn pack(p: Point, origin: Point) -> Result<Packed, Failure> {
    let q: Point = std::array::from_fn(|j| p[j] - origin[j]);
    if q.iter().any(|v| !v.is_finite() || v.abs() > LOCAL_LIMIT) {
        return Err(Failure::InvalidInput);
    }
    Ok([q[0] as f32, q[1] as f32, q[2] as f32, 0.0])
}

fn cpu_one(p: Point, seeds: &[Point], cancel: &AtomicBool) -> Result<Nearest, Failure> {
    check_cancel(cancel)?;
    let mut result = Nearest {
        seed: 0,
        distance: f64::INFINITY,
    };
    for (i, s) in seeds.iter().enumerate() {
        if i % 256 == 0 {
            check_cancel(cancel)?;
        }
        let d = (p[0] - s[0]).hypot(p[1] - s[1]).hypot(p[2] - s[2]);
        if d < result.distance {
            result = Nearest {
                seed: i as u32,
                distance: d,
            };
        }
    }
    if !result.distance.is_finite() {
        return Err(Failure::InvalidOutput);
    }
    Ok(result)
}

fn decode(values: Vec<Packed>, n: usize, seeds: usize) -> Result<Vec<Nearest>, Failure> {
    if values.len() != n {
        return Err(Failure::InvalidOutput);
    }
    values
        .into_iter()
        .map(|p| {
            if !p[0].is_finite()
                || p[0] < 0.0
                || !p[1].is_finite()
                || p[1] < 0.0
                || p[1].fract() != 0.0
                || p[1] >= seeds as f32
            {
                return Err(Failure::InvalidOutput);
            }
            Ok(Nearest {
                seed: p[1] as u32,
                distance: f64::from(p[0]),
            })
        })
        .collect()
}

/// Optional kernel on a borrowed engine; never initializes another device or
/// allocates another storage buffer. Exclusivity prevents concurrent buffer use.
pub struct NearestKernel<'a> {
    engine: &'a mut GpuEngine,
    pipeline: wgpu::ComputePipeline,
    bindings: wgpu::BindGroup,
}

impl<'a> NearestKernel<'a> {
    pub fn new(engine: &'a mut GpuEngine) -> Result<Self, Failure> {
        if engine.retired.load(Ordering::Acquire) {
            return Err(Failure::DeviceError);
        }
        let device = &engine.device;
        device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("NODES nearest-seed preview"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("NODES nearest-seed preview"),
            layout: None,
            module: &shader,
            entry_point: Some("nearest"),
            compilation_options: Default::default(),
            cache: None,
        });
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("NODES nearest-seed reused buffers"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: engine.lhs.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: engine.rhs.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: engine.output.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: engine.params.as_entire_binding(),
                },
            ],
        });
        let validation = pollster::block_on(device.pop_error_scope());
        let allocation = pollster::block_on(device.pop_error_scope());
        if validation.is_some() || allocation.is_some() || engine.retired.load(Ordering::Acquire) {
            return Err(Failure::DeviceError);
        }
        Ok(Self {
            engine,
            pipeline,
            bindings,
        })
    }

    fn dispatch(
        &mut self,
        points: &[Packed],
        seeds: &[Packed],
        cancel: &AtomicBool,
    ) -> Result<Vec<Packed>, Failure> {
        check_cancel(cancel)?;
        let e = &mut self.engine;
        if e.retired.load(Ordering::Acquire) {
            return Err(Failure::DeviceError);
        }
        if points.is_empty()
            || seeds.is_empty()
            || points.len() > e.capacity
            || seeds.len() > e.capacity
            || seeds.len() > MAX_SEEDS
            || points.len() * seeds.len() > TILE_PAIRS
        {
            return Err(Failure::ResourceLimit);
        }
        let mut words = [0_u32; 16];
        words[0] = points.len() as u32;
        words[1] = seeds.len() as u32;
        let size = points.len() as u64 * 16;
        e.queue
            .write_buffer(&e.lhs, 0, bytemuck::cast_slice(points));
        e.queue.write_buffer(&e.rhs, 0, bytemuck::cast_slice(seeds));
        e.queue
            .write_buffer(&e.params, 0, bytemuck::cast_slice(&words));
        let mut encoder = e
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bindings, &[]);
            pass.dispatch_workgroups((points.len() as u32).div_ceil(WORKGROUP), 1, 1);
        }
        encoder.copy_buffer_to_buffer(&e.output, 0, &e.readback, 0, size);
        e.queue.submit([encoder.finish()]);
        let slice = e.readback.slice(0..size);
        let (tx, rx) = mpsc::sync_channel(1);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        let start = Instant::now();
        let mapped = loop {
            if cancel.load(Ordering::Relaxed) {
                break Err(Failure::Cancelled);
            }
            if e.retired.load(Ordering::Acquire) || e.device.poll(wgpu::PollType::Poll).is_err() {
                break Err(Failure::DeviceError);
            }
            match rx.try_recv() {
                Ok(Ok(())) => break Ok(()),
                Ok(Err(_)) | Err(mpsc::TryRecvError::Disconnected) => break Err(Failure::Readback),
                Err(mpsc::TryRecvError::Empty) => {}
            }
            if start.elapsed() >= WAIT {
                break Err(Failure::Timeout);
            }
            thread::sleep(Duration::from_millis(1));
        };
        if let Err(reason) = mapped {
            e.retired.store(true, Ordering::Release);
            e.readback.unmap();
            return Err(reason);
        }
        let bytes = slice.get_mapped_range();
        let result = bytes
            .as_chunks::<16>().0.iter()
            .map(bytemuck::pod_read_unaligned)
            .collect();
        drop(bytes);
        e.readback.unmap();
        check_cancel(cancel)?;
        if e.retired.load(Ordering::Acquire) {
            return Err(Failure::DeviceError);
        }
        Ok(result)
    }
}

// Keep the existing explicit streaming contract during integration.
#[allow(clippy::too_many_arguments)]
fn sample(
    count: usize,
    point: impl Fn(usize) -> Point,
    seeds: &[Point],
    limits: Limits,
    tolerance: f64,
    validation: Validation,
    mut gpu: Option<&mut NearestKernel<'_>>,
    cancel: &AtomicBool,
    mut sink: impl FnMut(usize, &[Nearest], &TileReport) -> Result<(), Failure>,
) -> Result<(), Failure> {
    check_cancel(cancel)?;
    let mut tile = plan(count, seeds.len(), limits)?;
    if !tolerance.is_finite() || tolerance < 0.0 || seeds.iter().any(|&p| !finite(p)) {
        return Err(Failure::InvalidInput);
    }
    // Validate caller coordinates before the first delivery, including CPU-only jobs.
    for i in 0..count {
        if i % 256 == 0 {
            check_cancel(cancel)?;
        }
        if !finite(point(i)) {
            return Err(Failure::InvalidInput);
        }
    }
    if let Some(k) = gpu.as_ref() {
        tile = tile.min(k.engine.capacity);
    }
    let origin = seeds[0];
    let packed_seeds = if gpu.is_some() {
        seeds
            .iter()
            .map(|&p| pack(p, origin))
            .collect::<Result<Vec<_>, _>>()
    } else {
        Ok(Vec::new())
    };
    for offset in (0..count).step_by(tile) {
        check_cancel(cancel)?;
        let n = tile.min(count - offset);
        let mut report = TileReport {
            route: Route::Cpu,
            checked: 0,
            max_checked_distance_error: None,
            gpu_wall: None,
            validation_wall: Duration::ZERO,
            cpu_wall: Duration::ZERO,
            logical_gpu_buffer_bytes: 0,
            uploaded_bytes: 0,
            readback_bytes: 0,
            logical_host_scratch_bound: n * HOST_BYTES_PER_SAMPLE + seeds.len() * 16,
        };
        let mut accepted = None;
        if let Some(k) = gpu.as_deref_mut() {
            report.logical_gpu_buffer_bytes = k.engine.logical_buffer_bytes();
            let start = Instant::now();
            let candidate = (|| {
                let packed_seeds = packed_seeds.as_ref().map_err(|e| *e)?;
                if packed_seeds.len() > k.engine.capacity {
                    return Err(Failure::ResourceLimit);
                }
                let points = (offset..offset + n)
                    .map(|i| pack(point(i), origin))
                    .collect::<Result<Vec<_>, _>>()?;
                check_cancel(cancel)?;
                // Count attempted transfers conservatively, even if dispatch fails early.
                report.uploaded_bytes = ((n + packed_seeds.len()) * 16 + 64) as u64;
                report.readback_bytes = (n * 16) as u64;
                decode(k.dispatch(&points, packed_seeds, cancel)?, n, seeds.len())
            })();
            report.gpu_wall = Some(start.elapsed());
            match candidate {
                Ok(values) => {
                    let start = Instant::now();
                    let stride = match validation {
                        Validation::Full => 1,
                        Validation::SampledPreview => n.div_ceil(32).max(1),
                    };
                    let mut valid = true;
                    let mut max_error = 0.0_f64;
                    for (i, value) in values.iter().enumerate() {
                        if i % 256 == 0 {
                            check_cancel(cancel)?;
                        }
                        if i % stride != 0 && i + 1 != n {
                            continue;
                        }
                        let expected = cpu_one(point(offset + i), seeds, cancel)?;
                        let error = (value.distance - expected.distance).abs();
                        max_error = max_error.max(error);
                        report.checked += 1;
                        valid &= value.seed == expected.seed && error <= tolerance;
                    }
                    report.validation_wall = start.elapsed();
                    report.max_checked_distance_error = Some(max_error);
                    if valid {
                        report.route = match validation {
                            Validation::Full => Route::GpuVerified,
                            Validation::SampledPreview => Route::GpuSampledPreview,
                        };
                        accepted = Some(values);
                    } else {
                        report.route = Route::CpuFallback(Failure::InvalidOutput);
                    }
                }
                Err(Failure::Cancelled) => return Err(Failure::Cancelled),
                Err(reason) => report.route = Route::CpuFallback(reason),
            }
        }
        let values = match accepted {
            Some(values) => values,
            None => {
                let start = Instant::now();
                let mut values = Vec::with_capacity(n);
                for i in offset..offset + n {
                    values.push(cpu_one(point(i), seeds, cancel)?);
                }
                report.cpu_wall = start.elapsed();
                values
            }
        };
        check_cancel(cancel)?;
        sink(offset, &values, &report)?;
    }
    check_cancel(cancel)
}

/// x-fastest grid order; samples are generated from global indices so tile
/// boundaries do not restart the grid. A sampled label is not a polyhedral cell.
/// On error, discard any tiles previously delivered to the callback.
// Keep the existing explicit streaming contract during integration.
#[allow(clippy::too_many_arguments)]
pub fn sample_grid(
    grid: Grid,
    seeds: &[Point],
    limits: Limits,
    tolerance: f64,
    validation: Validation,
    gpu: Option<&mut NearestKernel<'_>>,
    cancel: &AtomicBool,
    sink: impl FnMut(usize, &[Nearest], &TileReport) -> Result<(), Failure>,
) -> Result<(), Failure> {
    sample(
        grid.count()?,
        |i| grid.point(i),
        seeds,
        limits,
        tolerance,
        validation,
        gpu,
        cancel,
        sink,
    )
}

/// Arbitrary point-cloud queries, preserving input order. Distances are in model
/// units. Does not mutate points, mesh topology or authoritative CAD geometry.
/// On error, discard any tiles previously delivered to the callback.
// Keep the existing explicit streaming contract during integration.
#[allow(clippy::too_many_arguments)]
pub fn sample_points(
    points: &[Point],
    seeds: &[Point],
    limits: Limits,
    tolerance: f64,
    validation: Validation,
    gpu: Option<&mut NearestKernel<'_>>,
    cancel: &AtomicBool,
    sink: impl FnMut(usize, &[Nearest], &TileReport) -> Result<(), Failure>,
) -> Result<(), Failure> {
    sample(
        points.len(),
        |i| points[i],
        seeds,
        limits,
        tolerance,
        validation,
        gpu,
        cancel,
        sink,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> Grid {
        Grid {
            origin: [0.; 3],
            spacing: [1.; 3],
            dimensions: [5, 3, 2],
        }
    }

    #[test]
    fn shader_is_valid_without_gpu() {
        let module = naga::front::wgsl::parse_str(SHADER).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
    }

    #[test]
    fn analytic_labels_duplicate_tie_and_tile_seam() {
        let seeds = [[0.; 3], [4., 0., 0.], [0.; 3]];
        let cancel = AtomicBool::new(false);
        let run = |tile_samples| {
            let mut result = Vec::new();
            sample_grid(
                grid(),
                &seeds,
                Limits {
                    tile_samples,
                    ..Limits::default()
                },
                1e-5,
                Validation::Full,
                None,
                &cancel,
                |offset, values, report| {
                    assert_eq!(offset, result.len());
                    assert_eq!(report.route, Route::Cpu);
                    result.extend_from_slice(values);
                    Ok(())
                },
            )
            .unwrap();
            result
        };
        let a = run(1);
        assert_eq!(a, run(7));
        assert_eq!(a, run(1024));
        assert_eq!(
            a[2],
            Nearest {
                seed: 0,
                distance: 2.
            }
        );
        assert_eq!(
            a[3],
            Nearest {
                seed: 1,
                distance: 1.
            }
        );
        assert!((a[29].distance - 5_f64.sqrt()).abs() < 1e-12);
    }

    #[test]
    fn original_f64_at_large_translation() {
        let cancel = AtomicBool::new(false);
        let o = 1e12;
        let points = [[o + 0.125, o, o], [o + 0.875, o, o]];
        let seeds = [[o, o, o], [o + 1., o, o]];
        let mut out = Vec::new();
        sample_points(
            &points,
            &seeds,
            Limits::default(),
            1e-5,
            Validation::Full,
            None,
            &cancel,
            |_, values, _| {
                out.extend_from_slice(values);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(
            out,
            [
                Nearest {
                    seed: 0,
                    distance: 0.125
                },
                Nearest {
                    seed: 1,
                    distance: 0.125
                }
            ]
        );
        assert_eq!(pack(points[0], seeds[0]).unwrap()[0], 0.125);
    }

    #[test]
    fn bounds_and_invalid_inputs() {
        let cancel = AtomicBool::new(false);
        assert_eq!(plan(1, 0, Limits::default()), Err(Failure::InvalidInput));
        assert_eq!(
            plan(MAX_SAMPLES, 4096, Limits::default()),
            Err(Failure::ResourceLimit)
        );
        assert_eq!(
            plan(
                1,
                1,
                Limits {
                    tile_samples: 1,
                    host_scratch_bytes: 111
                }
            ),
            Err(Failure::ResourceLimit)
        );
        assert_eq!(
            plan(
                100,
                1,
                Limits {
                    tile_samples: 100,
                    host_scratch_bytes: 16 + 96 * 3
                }
            ),
            Ok(3)
        );
        assert_eq!(
            Grid {
                origin: [1e20; 3],
                ..grid()
            }
            .count(),
            Err(Failure::InvalidInput)
        );
        let result = sample_points(
            &[[f64::NAN, 0., 0.]],
            &[[0.; 3]],
            Limits::default(),
            1e-5,
            Validation::Full,
            None,
            &cancel,
            |_, _, _| panic!("invalid input delivered"),
        );
        assert_eq!(result, Err(Failure::InvalidInput));
        assert_eq!(
            decode(vec![[1., 0.5, 0., 0.]], 1, 2),
            Err(Failure::InvalidOutput)
        );
        assert_eq!(
            decode(vec![[f32::NAN, 0., 0., 0.]], 1, 2),
            Err(Failure::InvalidOutput)
        );
    }

    #[test]
    fn cancellation_after_tile_stops_delivery() {
        let cancel = AtomicBool::new(false);
        let mut calls = 0;
        let result = sample_grid(
            grid(),
            &[[0.; 3]],
            Limits {
                tile_samples: 3,
                ..Limits::default()
            },
            1e-5,
            Validation::Full,
            None,
            &cancel,
            |_, _, _| {
                calls += 1;
                cancel.store(true, Ordering::Relaxed);
                Ok(())
            },
        );
        assert_eq!(calls, 1);
        assert_eq!(result, Err(Failure::Cancelled));
    }

    #[test]
    #[ignore = "requires a physical DX12 or Vulkan GPU"]
    fn hardware_matches_cpu_at_translated_points() {
        let cancel = AtomicBool::new(false);
        let mut e =
            GpuEngine::new(wgpu::Backends::VULKAN | wgpu::Backends::DX12, 1024, 1 << 20).unwrap();
        let mut k = NearestKernel::new(&mut e).unwrap();
        let g = Grid {
            origin: [1e10; 3],
            ..grid()
        };
        let seeds = [g.origin, [1e10 + 4., 1e10, 1e10], g.origin];
        let mut count = 0;
        sample_grid(
            g,
            &seeds,
            Limits {
                tile_samples: 7,
                ..Limits::default()
            },
            1e-5,
            Validation::Full,
            Some(&mut k),
            &cancel,
            |_, values, report| {
                assert_eq!(report.route, Route::GpuVerified);
                assert_eq!(report.checked, values.len());
                assert!(report.max_checked_distance_error.unwrap() <= 1e-5);
                count += values.len();
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(count, g.count().unwrap());
    }
}
