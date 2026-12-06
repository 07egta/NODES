//! wgpu adapter for the CPU-verified f32 vector batch contract.
use crate::compute::{
    AcceleratorFailure as Failure, Backend, ComputeError, ComputeMode, MAX_VECTOR_COUNT, Vector,
    VectorAccelerator, VectorResult, add_vectors,
};
use crate::compute_policy::{self, Mode, Precision, Profile, Resources, Route, Workload};
use std::future::Future;
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};

const WORKGROUP: u32 = 64;
const WAIT_LIMIT: Duration = Duration::from_secs(5);
const POLL_INTERVAL: Duration = Duration::from_millis(2);
const SHADER: &str = include_str!("compute_wgpu/vector_add.wgsl");
const VECTOR_BYTES: u64 = size_of::<[f32; 4]>() as u64;
const MAX_BUFFER_BYTES: u64 = MAX_VECTOR_COUNT as u64 * VECTOR_BYTES;
const PROFILE_LIMIT: usize = 16;
const CALIBRATION_SAMPLES: usize = 5;

/// Logical live allocations owned by one compute session, not physical VRAM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BufferStats {
    pub resident_bytes: u64,
    pub allocation_sets: u64,
}

/// Policy decision and verified result. A requested GPU route can still fall
/// back to CPU; inspect both fields.
#[derive(Debug, PartialEq)]
pub struct ScheduledVectorResult {
    pub route: Route,
    pub result: VectorResult,
}

/// Lazily initializes wgpu so invalid, empty and CPU-only batches need no device.
/// This can wait for the graphics driver. Use it on a worker or from a CLI.
#[derive(Default)]
pub struct WgpuVectorAccelerator {
    device: Option<Session>,
    last_adapter: Option<wgpu::AdapterInfo>,
    generation: u64,
    profiles: Vec<Profile>,
}

impl WgpuVectorAccelerator {
    /// The latest adapter selected by an initialization attempt, including
    /// after its session is retired. No receipt is carried to a new attempt.
    pub fn adapter_info(&self) -> Option<&wgpu::AdapterInfo> {
        self.last_adapter.as_ref()
    }

    /// Session-local counters; reset on device retirement.
    pub fn buffer_stats(&self) -> Option<BufferStats> {
        self.device.as_ref().map(|session| BufferStats {
            resident_bytes: session.buffers.as_ref().map_or(0, |b| b.capacity * 4),
            allocation_sets: session.allocation_sets,
        })
    }

    /// Release cached allocations, adapter receipt and timing profiles when
    /// the caller no longer needs GPU compute (e.g. idle or memory pressure).
    /// The next explicit GPU request lazily opens a new session.
    pub fn release_resources(&mut self) {
        self.retire();
        self.last_adapter = None;
    }

    fn retire(&mut self) {
        self.device = None;
        self.profiles.clear();
    }

    fn workload(&self, elements: usize) -> Workload {
        let bytes = (elements as u64).saturating_mul(VECTOR_BYTES);
        let warm = self
            .device
            .as_ref()
            .and_then(|session| session.buffers.as_ref())
            .is_some_and(|buffers| buffers.active_bytes == bytes);
        Workload {
            kernel_revision: 1,
            adapter_generation: self.generation,
            elements,
            upload_bytes: bytes.saturating_mul(2),
            download_bytes: bytes,
            cold: !warm,
        }
    }

    fn resources(&self, elements: usize) -> Resources {
        let bytes = (elements as u64).saturating_mul(VECTOR_BYTES);
        let limits = self.device.as_ref().map(|session| session.device.limits());
        let max_binding_bytes = limits.as_ref().map_or(0, |limits| {
            limits
                .max_buffer_size
                .min(u64::from(limits.max_storage_buffer_binding_size))
                .min(MAX_BUFFER_BYTES)
        });
        let capacity = self
            .device
            .as_ref()
            .and_then(|session| session.buffers.as_ref())
            .filter(|buffers| buffers.capacity >= bytes)
            .map(|buffers| buffers.capacity)
            .or_else(|| buffer_capacity(bytes, max_binding_bytes));
        Resources {
            available: self.device.is_some(),
            required_bytes: capacity.map_or(u64::MAX, |capacity| capacity * 4),
            budget_bytes: MAX_BUFFER_BYTES * 4,
            largest_binding_bytes: bytes,
            max_binding_bytes,
        }
    }

    /// Auto never initializes a driver or probes a workload speculatively.
    /// Only an explicitly calibrated, identical warm workload may use GPU.
    /// Exact f64 CAD operations must continue to use their own CPU APIs.
    pub fn add_auto(
        &mut self,
        lhs: &[Vector],
        rhs: &[Vector],
        cancel: &AtomicBool,
    ) -> Result<ScheduledVectorResult, ComputeError> {
        if self
            .device
            .as_ref()
            .is_some_and(|session| session.check_device().is_err())
        {
            self.retire();
        }
        let workload = self.workload(lhs.len());
        let profile = self
            .profiles
            .iter()
            .find(|p| p.workload == workload)
            .copied();
        let route = compute_policy::choose(
            Mode::Auto,
            Precision::ApproximateValidated,
            workload,
            self.resources(lhs.len()),
            profile,
        );
        let mode = if route == Route::GpuMeasured {
            ComputeMode::PreferAccelerator
        } else {
            ComputeMode::CpuOnly
        };
        let result = add_vectors(lhs, rhs, mode, Some(self), cancel)?;
        if mode == ComputeMode::PreferAccelerator && result.backend != Backend::AcceleratorVerified
        {
            self.profiles.retain(|p| p.workload != workload);
        }
        Ok(ScheduledVectorResult { route, result })
    }

    /// Explicit opt-in calibration, on a worker only. Warm up once and take
    /// five alternating paired wall-time samples, including CPU verification,
    /// packing, upload, dispatch and readback. Never learn from a fallback.
    /// The returned profile is local to this device session and exact size.
    pub fn calibrate(
        &mut self,
        lhs: &[Vector],
        rhs: &[Vector],
        cancel: &AtomicBool,
    ) -> Result<Option<Profile>, ComputeError> {
        let warmup = add_vectors(lhs, rhs, ComputeMode::PreferAccelerator, Some(self), cancel)?;
        if warmup.backend != Backend::AcceleratorVerified {
            self.profiles.clear();
            return Ok(None);
        }
        let workload = self.workload(lhs.len());
        self.profiles.retain(|p| p.workload != workload);
        let mut cpu = [Duration::ZERO; CALIBRATION_SAMPLES];
        let mut gpu = [Duration::ZERO; CALIBRATION_SAMPLES];
        for i in 0..CALIBRATION_SAMPLES {
            let measure_cpu = || {
                let start = Instant::now();
                add_vectors(lhs, rhs, ComputeMode::CpuOnly, None, cancel)?;
                Ok::<_, ComputeError>(start.elapsed())
            };
            if i % 2 == 0 {
                cpu[i] = measure_cpu()?;
            }
            let start = Instant::now();
            let result = add_vectors(lhs, rhs, ComputeMode::PreferAccelerator, Some(self), cancel)?;
            gpu[i] = start.elapsed();
            if result.backend != Backend::AcceleratorVerified
                || self.workload(lhs.len()) != workload
            {
                return Ok(None);
            }
            if i % 2 != 0 {
                cpu[i] = measure_cpu()?;
            }
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(ComputeError::Cancelled);
        }
        cpu.sort_unstable();
        gpu.sort_unstable();
        let profile = Profile {
            workload,
            samples: CALIBRATION_SAMPLES as u32,
            cpu_wall: cpu[CALIBRATION_SAMPLES / 2],
            gpu_wall: gpu[CALIBRATION_SAMPLES / 2],
        };
        if self.profiles.len() == PROFILE_LIMIT {
            self.profiles.remove(0);
        }
        self.profiles.push(profile);
        Ok(Some(profile))
    }
}

impl VectorAccelerator for WgpuVectorAccelerator {
    fn add(
        &mut self,
        lhs: &[Vector],
        rhs: &[Vector],
        cancel: &AtomicBool,
    ) -> Result<Vec<Vector>, Failure> {
        if lhs.len() != rhs.len() || lhs.len() > MAX_VECTOR_COUNT {
            return Err(Failure::ResourceLimit);
        }
        if lhs.is_empty() {
            return Ok(Vec::new());
        }
        if self.device.is_none() {
            self.last_adapter = None;
            self.profiles.clear();
            let session = Session::open(cancel, &mut self.last_adapter)?;
            self.generation = self.generation.wrapping_add(1);
            self.device = Some(session);
        }
        let result = self
            .device
            .as_mut()
            .expect("initialized session")
            .add(lhs, rhs, cancel);
        if result.is_err() {
            // A map or submission may still be in flight after cancellation or
            // timeout. Retire this device rather than reuse an uncertain state.
            self.retire();
        }
        result
    }
}

struct Session {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    device_lost: Arc<AtomicBool>,
    dispatch_failed: Arc<AtomicBool>,
    buffers: Option<BatchBuffers>,
    allocation_sets: u64,
}

/// One bounded, exclusively borrowed buffer set per session. Explicit binding
/// sizes keep WGSL arrayLength tied to the active workload, not capacity.
struct BatchBuffers {
    capacity: u64,
    active_bytes: u64,
    lhs: wgpu::Buffer,
    rhs: wgpu::Buffer,
    output: wgpu::Buffer,
    readback: wgpu::Buffer,
    bindings: wgpu::BindGroup,
}

fn buffer_capacity(bytes: u64, limit: u64) -> Option<u64> {
    let limit = limit.min(MAX_BUFFER_BYTES);
    if bytes == 0 || bytes > limit || !bytes.is_multiple_of(VECTOR_BYTES) {
        return None;
    }
    Some(
        bytes
            .next_power_of_two()
            .min(limit / VECTOR_BYTES * VECTOR_BYTES),
    )
}

fn bind_buffers(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    lhs: &wgpu::Buffer,
    rhs: &wgpu::Buffer,
    output: &wgpu::Buffer,
    bytes: u64,
) -> wgpu::BindGroup {
    let size = NonZeroU64::new(bytes);
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("NODES vector batch buffers"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: lhs,
                    offset: 0,
                    size,
                }),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: rhs,
                    offset: 0,
                    size,
                }),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: output,
                    offset: 0,
                    size,
                }),
            },
        ],
    })
}

impl BatchBuffers {
    fn new(session: &Session, capacity: u64, bytes: u64) -> Self {
        use wgpu::BufferUsages as U;
        let buffer = |usage| {
            session.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("NODES reusable vector buffer"),
                size: capacity,
                usage,
                mapped_at_creation: false,
            })
        };
        let lhs = buffer(U::STORAGE | U::COPY_DST);
        let rhs = buffer(U::STORAGE | U::COPY_DST);
        let output = buffer(U::STORAGE | U::COPY_SRC);
        let readback = buffer(U::MAP_READ | U::COPY_DST);
        let bindings = bind_buffers(&session.device, &session.layout, &lhs, &rhs, &output, bytes);
        Self {
            capacity,
            active_bytes: bytes,
            lhs,
            rhs,
            output,
            readback,
            bindings,
        }
    }
}

impl Session {
    fn open(
        cancel: &AtomicBool,
        last_adapter: &mut Option<wgpu::AdapterInfo>,
    ) -> Result<Self, Failure> {
        let deadline = Instant::now() + WAIT_LIMIT;
        check_wait(cancel, deadline, Failure::Unavailable)?;
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::GL,
            ..Default::default()
        });
        let adapter = wait_for(
            instance.request_adapter(&wgpu::RequestAdapterOptions::default()),
            cancel,
            deadline,
            Failure::Unavailable,
        )?
        .map_err(|_| Failure::Unavailable)?;
        *last_adapter = Some(adapter.get_info());
        let (device, queue) = wait_for(
            adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("NODES vector batch"),
                required_limits: wgpu::Limits::downlevel_defaults(),
                ..Default::default()
            }),
            cancel,
            deadline,
            Failure::Unavailable,
        )?
        .map_err(|_| Failure::Unavailable)?;

        let device_lost = Arc::new(AtomicBool::new(false));
        let lost = Arc::clone(&device_lost);
        device.set_device_lost_callback(move |_, _| lost.store(true, Ordering::Relaxed));
        let dispatch_failed = Arc::new(AtomicBool::new(false));
        let failed = Arc::clone(&dispatch_failed);
        device.on_uncaptured_error(Arc::new(move |_| failed.store(true, Ordering::Relaxed)));

        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("NODES vector addition"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("NODES vector addition"),
            layout: None,
            module: &shader,
            entry_point: Some("vector_add"),
            compilation_options: Default::default(),
            cache: None,
        });
        let compilation_error = wait_for(
            device.pop_error_scope(),
            cancel,
            deadline,
            Failure::Dispatch,
        )?;
        if compilation_error.is_some() || dispatch_failed.load(Ordering::Relaxed) {
            return Err(Failure::Dispatch);
        }
        let layout = pipeline.get_bind_group_layout(0);
        Ok(Self {
            device,
            queue,
            pipeline,
            layout,
            device_lost,
            dispatch_failed,
            buffers: None,
            allocation_sets: 0,
        })
    }

    fn add(
        &mut self,
        lhs: &[Vector],
        rhs: &[Vector],
        cancel: &AtomicBool,
    ) -> Result<Vec<Vector>, Failure> {
        let deadline = Instant::now() + WAIT_LIMIT;
        check_wait(cancel, deadline, Failure::Dispatch)?;
        self.check_device()?;
        let bytes = lhs.len() as u64 * VECTOR_BYTES;
        let workgroups = (lhs.len() as u32).div_ceil(WORKGROUP);
        let limits = self.device.limits();
        if bytes > limits.max_buffer_size
            || bytes > u64::from(limits.max_storage_buffer_binding_size)
            || workgroups > limits.max_compute_workgroups_per_dimension
        {
            return Err(Failure::ResourceLimit);
        }

        let max_bytes = limits
            .max_buffer_size
            .min(u64::from(limits.max_storage_buffer_binding_size));
        let capacity = buffer_capacity(bytes, max_bytes).ok_or(Failure::ResourceLimit)?;
        if self.buffers.as_ref().is_none_or(|b| b.capacity < bytes) {
            // The previous successful dispatch has been read back and unmapped.
            // Drop our old handles before allocating a larger set.
            self.buffers = None;
            self.buffers = Some(BatchBuffers::new(self, capacity, bytes));
            self.allocation_sets += 1;
        } else if let Some(buffers) = self.buffers.as_mut()
            && buffers.active_bytes != bytes
        {
            buffers.bindings = bind_buffers(
                &self.device,
                &self.layout,
                &buffers.lhs,
                &buffers.rhs,
                &buffers.output,
                bytes,
            );
            buffers.active_bytes = bytes;
        }
        self.check_device()?;
        let buffers = self.buffers.as_ref().expect("allocated batch buffers");
        let mut packed = Vec::with_capacity(lhs.len());
        pack_into(lhs, &mut packed, cancel, deadline)?;
        self.queue
            .write_buffer(&buffers.lhs, 0, bytemuck::cast_slice(&packed));
        // write_buffer copies its input immediately. Reuse the host staging
        // vector for the second upload, without keeping two packed inputs.
        pack_into(rhs, &mut packed, cancel, deadline)?;
        self.queue
            .write_buffer(&buffers.rhs, 0, bytemuck::cast_slice(&packed));
        drop(packed);
        check_wait(cancel, deadline, Failure::Dispatch)?;
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &buffers.bindings, &[]);
            pass.dispatch_workgroups(workgroups, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&buffers.output, 0, &buffers.readback, 0, bytes);
        self.queue.submit([encoder.finish()]);
        self.check_device()?;

        let slice = buffers.readback.slice(..bytes);
        let (sender, receiver) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        loop {
            check_wait(cancel, deadline, Failure::Readback)?;
            self.device
                .poll(wgpu::PollType::Poll)
                .map_err(|_| Failure::DeviceLost)?;
            self.check_device()?;
            match receiver.recv_timeout(POLL_INTERVAL) {
                Ok(Ok(())) => break,
                Ok(Err(_)) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(Failure::Readback);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }

        let mapped = slice.get_mapped_range();
        let packed: &[[f32; 4]] =
            bytemuck::try_cast_slice(&mapped).map_err(|_| Failure::Readback)?;
        let mut values = Vec::with_capacity(packed.len());
        for chunk in packed.chunks(256) {
            check_wait(cancel, deadline, Failure::Readback)?;
            values.extend(chunk.iter().map(|&[x, y, z, _]| [x, y, z]));
        }
        drop(mapped);
        buffers.readback.unmap();
        self.check_device()?;
        check_wait(cancel, deadline, Failure::Readback)?;
        Ok(values)
    }

    fn check_device(&self) -> Result<(), Failure> {
        if self.device_lost.load(Ordering::Relaxed) {
            return Err(Failure::DeviceLost);
        }
        if self.dispatch_failed.load(Ordering::Relaxed) {
            return Err(Failure::Dispatch);
        }
        Ok(())
    }
}

fn check_wait(cancel: &AtomicBool, deadline: Instant, failure: Failure) -> Result<(), Failure> {
    if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
        return Err(failure);
    }
    Ok(())
}

fn wait_for<F: Future>(
    future: F,
    cancel: &AtomicBool,
    deadline: Instant,
    failure: Failure,
) -> Result<F::Output, Failure> {
    let mut future = std::pin::pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        check_wait(cancel, deadline, failure)?;
        if let Poll::Ready(result) = future.as_mut().poll(&mut context) {
            return Ok(result);
        }
        thread::sleep(POLL_INTERVAL);
    }
}

fn pack_into(
    values: &[Vector],
    packed: &mut Vec<[f32; 4]>,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<(), Failure> {
    // Storage arrays use a 16-byte element stride in WGSL.
    packed.clear();
    for chunk in values.chunks(256) {
        check_wait(cancel, deadline, Failure::Dispatch)?;
        packed.extend(chunk.iter().map(|&[x, y, z]| [x, y, z, 0.0]));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_or_cancelled_batches_do_not_initialize_a_device() {
        let cancel = AtomicBool::new(false);
        let mut gpu = WgpuVectorAccelerator::default();
        let empty = add_vectors(
            &[],
            &[],
            ComputeMode::PreferAccelerator,
            Some(&mut gpu),
            &cancel,
        )
        .unwrap();
        assert_eq!(empty.backend, Backend::CpuForced);
        cancel.store(true, Ordering::Relaxed);
        assert!(
            add_vectors(
                &[[1.0; 3]],
                &[[2.0; 3]],
                ComputeMode::PreferAccelerator,
                Some(&mut gpu),
                &cancel,
            )
            .is_err()
        );
        assert!(gpu.adapter_info().is_none());
    }

    #[test]
    fn capacity_is_aligned_bounded_and_never_smaller_than_work() {
        assert_eq!(buffer_capacity(0, MAX_BUFFER_BYTES), None);
        assert_eq!(buffer_capacity(15, MAX_BUFFER_BYTES), None);
        assert_eq!(buffer_capacity(16, 15), None);
        assert_eq!(buffer_capacity(65 * 16, MAX_BUFFER_BYTES), Some(2048));
        assert_eq!(buffer_capacity(65 * 16, 1100), Some(1088));
        assert_eq!(
            buffer_capacity(MAX_BUFFER_BYTES, u64::MAX),
            Some(MAX_BUFFER_BYTES)
        );
        assert_eq!(buffer_capacity(MAX_BUFFER_BYTES + 16, u64::MAX), None);
    }

    #[test]
    fn host_staging_reuse_clears_previous_values() {
        let cancel = AtomicBool::new(false);
        let deadline = Instant::now() + WAIT_LIMIT;
        let mut packed = Vec::with_capacity(4);
        pack_into(&[[1.0; 3]; 4], &mut packed, &cancel, deadline).unwrap();
        let allocation = packed.as_ptr();
        pack_into(&[[2.0, 3.0, 4.0]], &mut packed, &cancel, deadline).unwrap();
        assert_eq!(packed, [[2.0, 3.0, 4.0, 0.0]]);
        assert_eq!(packed.as_ptr(), allocation);
    }

    #[test]
    fn auto_and_empty_calibration_do_not_initialize_a_device() {
        let mut gpu = WgpuVectorAccelerator::default();
        let cancel = AtomicBool::new(false);
        let result = gpu.add_auto(&[[1.0; 3]], &[[2.0; 3]], &cancel).unwrap();
        assert_eq!(result.route, Route::CpuUnavailable);
        assert_eq!(result.result.values, [[3.0; 3]]);
        assert_eq!(gpu.calibrate(&[], &[], &cancel), Ok(None));
        assert!(gpu.adapter_info().is_none());
        assert!(gpu.buffer_stats().is_none());
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(
            gpu.add_auto(&[[1.0; 3]], &[[2.0; 3]], &cancel),
            Err(ComputeError::Cancelled)
        );
    }

    #[test]
    #[ignore = "requires a compute-capable wgpu OpenGL adapter, including software adapters"]
    fn wgpu_matches_cpu_across_workgroup_boundaries_and_reuses_session() {
        let mut gpu = WgpuVectorAccelerator::default();
        let cancel = AtomicBool::new(false);
        for (batch, (size, allocation_sets)) in
            [(65, 1), (1, 1), (127, 1), (4097, 2), (64, 2), (64, 2)]
                .into_iter()
                .enumerate()
        {
            // Change even the overlapping prefix on every request: stale
            // buffer contents must never pass the verified GPU path.
            let offset = batch as f32 * 17.0;
            let lhs: Vec<_> = (0..size)
                .map(|i| [i as f32 + offset, 0.25, -3.0])
                .collect();
            let rhs = vec![[2.0, 0.75, 5.0]; size];
            let result = add_vectors(
                &lhs,
                &rhs,
                ComputeMode::PreferAccelerator,
                Some(&mut gpu),
                &cancel,
            )
            .unwrap();
            assert_eq!(result.backend, Backend::AcceleratorVerified);
            assert_eq!(result.values.len(), size);
            assert_eq!(
                result.values[size - 1],
                [(size - 1) as f32 + offset + 2.0, 1.0, 2.0]
            );
            let stats = gpu.buffer_stats().unwrap();
            assert_eq!(stats.allocation_sets, allocation_sets);
            assert!(stats.resident_bytes <= MAX_BUFFER_BYTES * 4);
        }
        eprintln!("wgpu adapter: {:?}", gpu.adapter_info().unwrap());
    }

    #[test]
    #[ignore = "requires a compute-capable wgpu OpenGL adapter"]
    fn calibration_is_exact_size_and_lost_device_invalidates_profiles() {
        let mut gpu = WgpuVectorAccelerator::default();
        let cancel = AtomicBool::new(false);
        let lhs = [[1.0; 3]; 65];
        let rhs = [[2.0; 3]; 65];
        let profile = gpu.calibrate(&lhs, &rhs, &cancel).unwrap().unwrap();
        assert_eq!(profile.samples, 5);
        assert!(!profile.workload.cold);
        assert_eq!(gpu.profiles.len(), 1);
        let auto = gpu.add_auto(&lhs, &rhs, &cancel).unwrap();
        assert_eq!(auto.result.values, [[3.0; 3]; 65]);
        assert_eq!(
            auto.route,
            compute_policy::choose(
                Mode::Auto,
                Precision::ApproximateValidated,
                profile.workload,
                gpu.resources(lhs.len()),
                Some(profile),
            )
        );
        assert_eq!(
            gpu.add_auto(&lhs[..1], &rhs[..1], &cancel).unwrap().route,
            Route::CpuUnmeasured
        );
        gpu.device
            .as_ref()
            .unwrap()
            .device_lost
            .store(true, Ordering::Relaxed);
        assert_eq!(
            gpu.add_auto(&lhs, &rhs, &cancel).unwrap().route,
            Route::CpuUnavailable
        );
        assert!(gpu.profiles.is_empty());
        assert!(gpu.buffer_stats().is_none());
        gpu.release_resources();
        assert!(gpu.adapter_info().is_none());
    }

    #[test]
    #[ignore = "requires a wgpu GL adapter (a software adapter suffices)"]
    fn device_loss_fallback_preserves_adapter_receipt_without_reusing_device() {
        let lhs = [[1., 2., 3.]];
        let rhs = [[4., 5., 6.]];
        let cancel = AtomicBool::new(false);
        let mut accelerator = WgpuVectorAccelerator::default();
        let first = add_vectors(
            &lhs,
            &rhs,
            ComputeMode::PreferAccelerator,
            Some(&mut accelerator),
            &cancel,
        )
        .expect("initial vector dispatch");
        assert_eq!(first.backend, Backend::AcceleratorVerified);
        let adapter_name = accelerator
            .adapter_info()
            .expect("selected adapter")
            .name
            .clone();
        assert!(!adapter_name.is_empty());

        // Simulate the real device-lost callback without destabilizing a driver.
        accelerator
            .device
            .as_ref()
            .expect("active session")
            .device_lost
            .store(true, Ordering::Relaxed);
        let fallback = add_vectors(
            &lhs,
            &rhs,
            ComputeMode::PreferAccelerator,
            Some(&mut accelerator),
            &cancel,
        )
        .expect("CPU fallback");
        assert_eq!(fallback.backend, Backend::CpuFallback(Failure::DeviceLost));
        assert_eq!(fallback.values, [[5., 7., 9.]]);
        assert!(
            accelerator.device.is_none(),
            "lost devices must never be reused"
        );
        assert_eq!(
            accelerator.adapter_info().map(|info| info.name.as_str()),
            Some(adapter_name.as_str())
        );

        // A distinct reinitialization cancelled before adapter selection must
        // not attribute that fresh failure to a previous adapter.
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(
            accelerator.add(&lhs, &rhs, &cancel),
            Err(Failure::Unavailable)
        );
        assert!(accelerator.adapter_info().is_none());
    }
}
