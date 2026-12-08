//! Opt-in native GPU experiment, not linked into the desktop executable.
//! Full CPU validation is deliberate; these timings do not imply acceleration.
//! Inputs are already-local f32 previews, never authoritative f64 geometry.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

// Compile the existing NODES contract here without importing the GUI or changing
// the root workspace. These are this crate's types, not a linked desktop API.
#[path = "../../../src/compute.rs"]
pub mod compute;
pub mod fields;
pub mod nearest;

pub type Packed = [f32; 4];
pub type Reference = [f64; 4];
pub const MAX_COUNT: usize = compute::MAX_VECTOR_COUNT;
const WAIT: Duration = Duration::from_secs(10);
const WORKGROUP: u32 = 64;
const SHADER: &str = include_str!("batch.wgsl");

#[derive(Clone, Copy, Debug)]
pub enum Operation {
    Add,
    Affine([[f32; 4]; 3]),
    Distance,
    NormalFromEdges,
    SphereSdf,
}

impl Operation {
    fn words(self, count: usize) -> [u32; 16] {
        let mut words = [0; 16];
        words[0] = count as u32;
        words[1] = match self {
            Self::Add => 0,
            Self::Affine(rows) => {
                for (i, row) in rows.iter().enumerate() {
                    for (j, value) in row.iter().enumerate() {
                        words[4 + i * 4 + j] = value.to_bits();
                    }
                }
                1
            }
            Self::Distance => 2,
            Self::NormalFromEdges => 3,
            Self::SphereSdf => 4,
        };
        words
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Unavailable,
    ResourceLimit,
    DeviceError,
    Timeout,
    Readback,
    InvalidOutput,
    Cancelled,
    InvalidInput,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Cpu,
    CpuFallback(Failure),
    GpuVerified,
}

#[derive(Clone, Copy, Debug)]
pub struct Tolerance {
    pub absolute: f64,
    pub relative: f64,
}

#[derive(Debug)]
pub struct Report {
    pub values: Vec<Reference>,
    pub backend: Backend,
    pub cpu_wall: Duration,
    pub gpu_wall: Option<Duration>,
    pub validation_wall: Option<Duration>,
    pub max_abs_error: Option<f64>,
    // Logical live allocation only; excludes driver, queue staging and host memory.
    pub gpu_buffer_bytes: u64,
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), Failure> {
    if cancel.load(Ordering::Relaxed) {
        Err(Failure::Cancelled)
    } else {
        Ok(())
    }
}

fn validate(op: Operation, a: &[Packed], b: &[Packed], cancel: &AtomicBool) -> Result<(), Failure> {
    check_cancel(cancel)?;
    if a.len() != b.len() {
        return Err(Failure::InvalidInput);
    }
    if a.len() > MAX_COUNT {
        return Err(Failure::ResourceLimit);
    }
    if let Operation::Affine(rows) = op
        && rows.iter().flatten().any(|v| !v.is_finite())
    {
        return Err(Failure::InvalidInput);
    }
    for (i, (a, b)) in a.iter().zip(b).enumerate() {
        if i % 256 == 0 {
            check_cancel(cancel)?;
        }
        if a.iter().chain(b).any(|v| !v.is_finite())
            || matches!(op, Operation::SphereSdf) && b[3] < 0.0
        {
            return Err(Failure::InvalidInput);
        }
    }
    check_cancel(cancel)
}

fn length(v: [f64; 3]) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}

/// Independent f64 arithmetic on the explicitly approximate f32 inputs.
pub fn cpu_reference(
    op: Operation,
    a: &[Packed],
    b: &[Packed],
    cancel: &AtomicBool,
) -> Result<Vec<Reference>, Failure> {
    validate(op, a, b, cancel)?;
    let mut result = Vec::with_capacity(a.len());
    for (i, (a, b)) in a.iter().zip(b).enumerate() {
        if i % 256 == 0 {
            check_cancel(cancel)?;
        }
        let a = a.map(f64::from);
        let b = b.map(f64::from);
        let xyz: [f64; 3] = match op {
            Operation::Add => std::array::from_fn(|j| a[j] + b[j]),
            Operation::Affine(rows) => rows.map(|row| {
                f64::from(row[0]) * a[0]
                    + f64::from(row[1]) * a[1]
                    + f64::from(row[2]) * a[2]
                    + f64::from(row[3])
            }),
            Operation::Distance | Operation::SphereSdf => {
                let d = length(std::array::from_fn(|j| a[j] - b[j]));
                [
                    if matches!(op, Operation::SphereSdf) {
                        d - b[3]
                    } else {
                        d
                    },
                    0.0,
                    0.0,
                ]
            }
            Operation::NormalFromEdges => {
                let n = [
                    a[1] * b[2] - a[2] * b[1],
                    a[2] * b[0] - a[0] * b[2],
                    a[0] * b[1] - a[1] * b[0],
                ];
                let norm = length(n);
                if norm > 0.0 {
                    n.map(|v| v / norm)
                } else {
                    [0.0; 3]
                }
            }
        };
        result.push([xyz[0], xyz[1], xyz[2], 0.0]);
    }
    check_cancel(cancel)?;
    Ok(result)
}

fn compare(
    candidate: &[Packed],
    reference: &[Reference],
    tolerance: Tolerance,
    cancel: &AtomicBool,
) -> Result<(bool, f64), Failure> {
    if candidate.len() != reference.len() {
        return Err(Failure::InvalidOutput);
    }
    let mut accepted = true;
    let mut max_error = 0.0_f64;
    for (i, (a, b)) in candidate.iter().zip(reference).enumerate() {
        if i % 256 == 0 {
            check_cancel(cancel)?;
        }
        for (&a, &b) in a.iter().zip(b) {
            let a = f64::from(a);
            if !a.is_finite() || !b.is_finite() {
                return Err(Failure::InvalidOutput);
            }
            let error = (a - b).abs();
            max_error = max_error.max(error);
            let bound = tolerance.absolute + tolerance.relative * b.abs();
            if !bound.is_finite() || error > bound {
                accepted = false;
            }
        }
    }
    check_cancel(cancel)?;
    Ok((accepted, max_error))
}

/// One in-flight job, one retained pipeline and one retained buffer set per device.
/// A session with a failed/abandoned submission is retired, never reused.
pub struct GpuEngine {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    bindings: wgpu::BindGroup,
    lhs: wgpu::Buffer,
    rhs: wgpu::Buffer,
    output: wgpu::Buffer,
    readback: wgpu::Buffer,
    params: wgpu::Buffer,
    capacity: usize,
    retired: Arc<AtomicBool>,
    info: wgpu::AdapterInfo,
}

impl GpuEngine {
    /// Call on a worker, never the GUI thread. DX12 or Vulkan on Windows; Vulkan on Linux.
    /// Driver initialization itself has no hard deadline in this experiment.
    pub fn new(backends: wgpu::Backends, capacity: usize, budget: u64) -> Result<Self, Failure> {
        if capacity == 0 || capacity > MAX_COUNT || 64 * capacity as u64 + 64 > budget {
            return Err(Failure::ResourceLimit);
        }
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends,
            ..Default::default()
        });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .map_err(|_| Failure::Unavailable)?;
        let info = adapter.get_info();
        if info.device_type == wgpu::DeviceType::Cpu {
            return Err(Failure::Unavailable);
        }
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .map_err(|_| Failure::Unavailable)?;
        let limits = device.limits();
        let size = capacity as u64 * 16;
        if size > limits.max_buffer_size
            || size > u64::from(limits.max_storage_buffer_binding_size)
            || (capacity as u32).div_ceil(WORKGROUP) > limits.max_compute_workgroups_per_dimension
            || WORKGROUP > limits.max_compute_workgroup_size_x
            || WORKGROUP > limits.max_compute_invocations_per_workgroup
        {
            return Err(Failure::ResourceLimit);
        }
        let retired = Arc::new(AtomicBool::new(false));
        let failed = Arc::clone(&retired);
        device.on_uncaptured_error(Arc::new(move |_: wgpu::Error| {
            failed.store(true, Ordering::Release);
        }));
        let lost = Arc::clone(&retired);
        device.set_device_lost_callback(move |_, _| {
            lost.store(true, Ordering::Release);
        });
        device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("NODES approximate batch"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("NODES approximate batch"),
            layout: None,
            module: &shader,
            entry_point: Some("batch"),
            compilation_options: Default::default(),
            cache: None,
        });
        let make = |size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        use wgpu::BufferUsages as U;
        let lhs = make(size, U::STORAGE | U::COPY_DST);
        let rhs = make(size, U::STORAGE | U::COPY_DST);
        let output = make(size, U::STORAGE | U::COPY_SRC);
        let readback = make(size, U::MAP_READ | U::COPY_DST);
        let params = make(64, U::UNIFORM | U::COPY_DST);
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("NODES persistent batch bindings"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: lhs.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: rhs.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: output.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: params.as_entire_binding(),
                },
            ],
        });
        let validation = pollster::block_on(device.pop_error_scope());
        let allocation = pollster::block_on(device.pop_error_scope());
        if validation.is_some() || allocation.is_some() || retired.load(Ordering::Acquire) {
            return Err(Failure::DeviceError);
        }
        Ok(Self {
            device,
            queue,
            pipeline,
            bindings,
            lhs,
            rhs,
            output,
            readback,
            params,
            capacity,
            retired,
            info,
        })
    }

    pub fn adapter_info(&self) -> &wgpu::AdapterInfo {
        &self.info
    }

    pub fn logical_buffer_bytes(&self) -> u64 {
        64 * self.capacity as u64 + 64
    }

    fn dispatch(
        &mut self,
        op: Operation,
        a: &[Packed],
        b: &[Packed],
        cancel: &AtomicBool,
    ) -> Result<Vec<Packed>, Failure> {
        validate(op, a, b, cancel)?;
        if a.is_empty() {
            return Ok(Vec::new());
        }
        if a.len() > self.capacity {
            return Err(Failure::ResourceLimit);
        }
        if self.retired.load(Ordering::Acquire) {
            return Err(Failure::DeviceError);
        }
        self.queue
            .write_buffer(&self.lhs, 0, bytemuck::cast_slice(a));
        self.queue
            .write_buffer(&self.rhs, 0, bytemuck::cast_slice(b));
        self.submit_batch(a.len(), &op.words(a.len()), cancel)
    }

    // The scalar-field kernel uploads grid metadata instead of full point arrays.
    // Both routes share the existing submission, timeout, retirement and readback.
    // Callers must validate count, cancellation and device state before queue writes.
    fn submit_batch(
        &mut self,
        count: usize,
        words: &[u32; 16],
        cancel: &AtomicBool,
    ) -> Result<Vec<Packed>, Failure> {
        let size = count as u64 * 16;
        self.queue
            .write_buffer(&self.params, 0, bytemuck::cast_slice(words));
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bindings, &[]);
            pass.dispatch_workgroups((count as u32).div_ceil(WORKGROUP), 1, 1);
        }
        encoder.copy_buffer_to_buffer(&self.output, 0, &self.readback, 0, size);
        // Once uploaded, submit so queue writes do not accumulate across cancelled jobs.
        self.queue.submit([encoder.finish()]);
        self.readback_packed(count, cancel)
    }

    // All kernels share the same timeout, cancellation and device retirement.
    // The caller has submitted a copy of count packed values to readback.
    fn readback_packed(
        &mut self,
        count: usize,
        cancel: &AtomicBool,
    ) -> Result<Vec<Packed>, Failure> {
        let slice = self.readback.slice(0..count as u64 * 16);
        let (tx, rx) = mpsc::sync_channel(1);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        let start = Instant::now();
        let mapped = loop {
            if cancel.load(Ordering::Relaxed) {
                break Err(Failure::Cancelled);
            }
            if self.retired.load(Ordering::Acquire)
                || self.device.poll(wgpu::PollType::Poll).is_err()
            {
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
            self.retired.store(true, Ordering::Release);
            // Abort pending mapping (or release a completed but abandoned mapping).
            self.readback.unmap();
            return Err(reason);
        }
        let bytes = slice.get_mapped_range();
        let result: Vec<Packed> = bytes
            .as_chunks::<16>()
            .0
            .iter()
            .map(|chunk| bytemuck::pod_read_unaligned(chunk))
            .collect();
        drop(bytes);
        self.readback.unmap();
        check_cancel(cancel)?;
        if self.retired.load(Ordering::Acquire) {
            return Err(Failure::DeviceError);
        }
        Ok(result)
    }
}

/// Verification-only execution: CPU result is always available as a fallback.
/// Exact CAD operations must stay outside this API.
pub fn execute(
    op: Operation,
    a: &[Packed],
    b: &[Packed],
    tolerance: Tolerance,
    gpu: Option<&mut GpuEngine>,
    cancel: &AtomicBool,
) -> Result<Report, Failure> {
    if !tolerance.absolute.is_finite()
        || tolerance.absolute < 0.0
        || !tolerance.relative.is_finite()
        || tolerance.relative < 0.0
    {
        return Err(Failure::InvalidInput);
    }
    let start = Instant::now();
    let reference = cpu_reference(op, a, b, cancel)?;
    let mut report = Report {
        values: reference,
        backend: Backend::Cpu,
        cpu_wall: start.elapsed(),
        gpu_wall: None,
        validation_wall: None,
        max_abs_error: None,
        gpu_buffer_bytes: 0,
    };
    if let Some(gpu) = gpu.filter(|_| !a.is_empty()) {
        report.gpu_buffer_bytes = gpu.logical_buffer_bytes();
        let start = Instant::now();
        let candidate = gpu.dispatch(op, a, b, cancel);
        report.gpu_wall = Some(start.elapsed());
        check_cancel(cancel)?;
        match candidate {
            Ok(candidate) => {
                let start = Instant::now();
                let compared = compare(&candidate, &report.values, tolerance, cancel);
                report.validation_wall = Some(start.elapsed());
                match compared {
                    Ok((accepted, error)) => {
                        report.max_abs_error = Some(error);
                        if accepted {
                            report.values =
                                candidate.into_iter().map(|p| p.map(f64::from)).collect();
                            report.backend = Backend::GpuVerified;
                        } else {
                            report.backend = Backend::CpuFallback(Failure::InvalidOutput);
                        }
                    }
                    Err(Failure::Cancelled) => return Err(Failure::Cancelled),
                    Err(reason) => report.backend = Backend::CpuFallback(reason),
                }
            }
            Err(Failure::Cancelled) => return Err(Failure::Cancelled),
            Err(reason) => report.backend = Backend::CpuFallback(reason),
        }
    }
    check_cancel(cancel)?;
    Ok(report)
}

impl compute::VectorAccelerator for GpuEngine {
    fn add(
        &mut self,
        lhs: &[compute::Vector],
        rhs: &[compute::Vector],
        cancel: &AtomicBool,
    ) -> Result<Vec<compute::Vector>, compute::AcceleratorFailure> {
        use compute::AcceleratorFailure as E;
        if lhs.len() != rhs.len() || lhs.len() > self.capacity {
            return Err(E::ResourceLimit);
        }
        let pack = |xs: &[compute::Vector]| {
            xs.iter()
                .map(|p| [p[0], p[1], p[2], 0.0])
                .collect::<Vec<_>>()
        };
        let a = pack(lhs);
        let b = pack(rhs);
        self.dispatch(Operation::Add, &a, &b, cancel)
            .map(|values| values.into_iter().map(|p| [p[0], p[1], p[2]]).collect())
            .map_err(|failure| match failure {
                Failure::Unavailable => E::Unavailable,
                Failure::ResourceLimit => E::ResourceLimit,
                Failure::DeviceError => E::DeviceLost,
                Failure::Readback | Failure::Timeout => E::Readback,
                Failure::InvalidInput | Failure::InvalidOutput => E::InvalidOutput,
                Failure::Cancelled => E::Dispatch,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOL: Tolerance = Tolerance {
        absolute: 1e-5,
        relative: 1e-6,
    };

    #[test]
    fn shader_parses_and_validates_without_gpu() {
        let module = naga::front::wgsl::parse_str(SHADER).expect("WGSL parse");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .expect("WGSL validation");
    }

    #[test]
    fn cpu_geometry_and_no_gpu_fallback() {
        let cancel = AtomicBool::new(false);
        let a = [[3., 4., 0., 0.]];
        let b = [[0., 0., 0., 2.]];
        let cases = [
            (Operation::Add, [3., 4., 0., 0.]),
            (Operation::Distance, [5., 0., 0., 0.]),
            (Operation::SphereSdf, [3., 0., 0., 0.]),
            (
                Operation::Affine([[2., 0., 0., 1.], [0., 3., 0., -1.], [0., 0., 1., 5.]]),
                [7., 11., 5., 0.],
            ),
        ];
        for (op, expected) in cases {
            let r = execute(op, &a, &b, TOL, None, &cancel).unwrap();
            assert_eq!(r.backend, Backend::Cpu);
            assert_eq!(r.values, vec![expected]);
            assert!(r.gpu_wall.is_none());
        }
        assert_eq!(
            cpu_reference(
                Operation::NormalFromEdges,
                &[[1., 0., 0., 0.]],
                &[[0., 1., 0., 0.]],
                &cancel
            )
            .unwrap(),
            vec![[0., 0., 1., 0.]]
        );
        assert_eq!(
            cpu_reference(Operation::NormalFromEdges, &a, &a, &cancel).unwrap(),
            vec![[0.; 4]]
        );
    }

    #[test]
    fn invalid_and_cancelled_inputs_are_rejected() {
        let cancel = AtomicBool::new(false);
        let a = [[0.; 4]];
        assert_eq!(
            cpu_reference(Operation::Add, &a, &[], &cancel),
            Err(Failure::InvalidInput)
        );
        assert_eq!(
            cpu_reference(Operation::SphereSdf, &a, &[[0., 0., 0., -1.]], &cancel),
            Err(Failure::InvalidInput)
        );
        assert_eq!(
            cpu_reference(Operation::Add, &a, &[[f32::NAN; 4]], &cancel),
            Err(Failure::InvalidInput)
        );
        let huge = vec![[0.; 4]; MAX_COUNT + 1];
        assert_eq!(
            cpu_reference(Operation::Add, &huge, &huge, &cancel),
            Err(Failure::ResourceLimit)
        );
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(
            cpu_reference(Operation::Add, &a, &a, &cancel),
            Err(Failure::Cancelled)
        );
    }

    #[test]
    fn validation_rejects_wrong_results_and_nan() {
        let cancel = AtomicBool::new(false);
        let reference = [[1., 2., 3., 0.]];
        assert_eq!(
            compare(&[[1., 2., 3., 0.]], &reference, TOL, &cancel),
            Ok((true, 0.))
        );
        assert_eq!(
            compare(&[[2., 2., 3., 0.]], &reference, TOL, &cancel),
            Ok((false, 1.))
        );
        assert_eq!(
            compare(&[[f32::NAN; 4]], &reference, TOL, &cancel),
            Err(Failure::InvalidOutput)
        );
        assert_eq!(
            compare(&[], &reference, TOL, &cancel),
            Err(Failure::InvalidOutput)
        );
    }

    #[test]
    fn packed_uniform_layout() {
        let rows = [[1., 2., 3., 4.], [5., 6., 7., 8.], [9., 10., 11., 12.]];
        let words = Operation::Affine(rows).words(65);
        assert_eq!(std::mem::size_of_val(&words), 64);
        assert_eq!(&words[..4], &[65, 1, 0, 0]);
        assert_eq!(f32::from_bits(words[4]), 1.);
        assert_eq!(f32::from_bits(words[15]), 12.);
    }
}
