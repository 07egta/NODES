//! wgpu adapter for the CPU-verified f32 vector batch contract.
use crate::compute::{AcceleratorFailure as Failure, MAX_VECTOR_COUNT, Vector, VectorAccelerator};
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};

const WORKGROUP: u32 = 64;
const WAIT_LIMIT: Duration = Duration::from_secs(5);
const POLL_INTERVAL: Duration = Duration::from_millis(2);
const SHADER: &str = include_str!("compute_wgpu/vector_add.wgsl");

/// Lazily initializes wgpu so invalid, empty and CPU-only batches need no device.
/// This can wait for the graphics driver. Use it on a worker or from a CLI.
#[derive(Default)]
pub struct WgpuVectorAccelerator {
    device: Option<Session>,
    last_adapter: Option<wgpu::AdapterInfo>,
}

impl WgpuVectorAccelerator {
    /// The latest adapter selected by an initialization attempt, including
    /// after its session is retired. No receipt is carried to a new attempt.
    pub fn adapter_info(&self) -> Option<&wgpu::AdapterInfo> {
        self.last_adapter.as_ref()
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
        let session = match &self.device {
            Some(session) => session,
            None => {
                self.last_adapter = None;
                self.device
                    .insert(Session::open(cancel, &mut self.last_adapter)?)
            }
        };
        let result = session.add(lhs, rhs, cancel);
        if result.is_err() {
            // A map or submission may still be in flight after cancellation or
            // timeout. Retire this device rather than reuse an uncertain state.
            self.device = None;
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
        })
    }

    fn add(
        &self,
        lhs: &[Vector],
        rhs: &[Vector],
        cancel: &AtomicBool,
    ) -> Result<Vec<Vector>, Failure> {
        use wgpu::BufferUsages as U;

        let deadline = Instant::now() + WAIT_LIMIT;
        check_wait(cancel, deadline, Failure::Dispatch)?;
        self.check_device()?;
        let bytes = lhs.len() as u64 * size_of::<[f32; 4]>() as u64;
        let workgroups = (lhs.len() as u32).div_ceil(WORKGROUP);
        let limits = self.device.limits();
        if bytes > limits.max_buffer_size
            || bytes > u64::from(limits.max_storage_buffer_binding_size)
            || workgroups > limits.max_compute_workgroups_per_dimension
        {
            return Err(Failure::ResourceLimit);
        }

        let lhs_data = pack(lhs, cancel, deadline)?;
        let rhs_data = pack(rhs, cancel, deadline)?;
        let buffer = |usage| {
            self.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: bytes,
                usage,
                mapped_at_creation: false,
            })
        };
        let lhs = buffer(U::STORAGE | U::COPY_DST);
        let rhs = buffer(U::STORAGE | U::COPY_DST);
        let output = buffer(U::STORAGE | U::COPY_SRC);
        let readback = buffer(U::MAP_READ | U::COPY_DST);
        let bindings = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("NODES vector batch buffers"),
            layout: &self.layout,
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
            ],
        });
        check_wait(cancel, deadline, Failure::Dispatch)?;
        self.queue
            .write_buffer(&lhs, 0, bytemuck::cast_slice(&lhs_data));
        self.queue
            .write_buffer(&rhs, 0, bytemuck::cast_slice(&rhs_data));
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bindings, &[]);
            pass.dispatch_workgroups(workgroups, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, bytes);
        self.queue.submit([encoder.finish()]);
        self.check_device()?;

        let slice = readback.slice(..);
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
        readback.unmap();
        self.check_device()?;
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

fn pack(
    values: &[Vector],
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<Vec<[f32; 4]>, Failure> {
    // Storage arrays use a 16-byte element stride in WGSL.
    let mut packed = Vec::with_capacity(values.len());
    for chunk in values.chunks(256) {
        check_wait(cancel, deadline, Failure::Dispatch)?;
        packed.extend(chunk.iter().map(|&[x, y, z]| [x, y, z, 0.0]));
    }
    Ok(packed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compute::{Backend, ComputeMode, add_vectors};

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
    #[ignore = "requires a compute-capable wgpu OpenGL adapter, including software adapters"]
    fn wgpu_matches_cpu_across_workgroup_boundaries_and_reuses_session() {
        let mut gpu = WgpuVectorAccelerator::default();
        let cancel = AtomicBool::new(false);
        for size in [65, 1, 4097] {
            let lhs: Vec<_> = (0..size).map(|i| [i as f32, 0.25, -3.0]).collect();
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
            assert_eq!(result.values[size - 1], [(size - 1) as f32 + 2.0, 1.0, 2.0]);
        }
        eprintln!("wgpu adapter: {:?}", gpu.adapter_info().unwrap());
    }

    #[test]
    #[ignore = "requires a wgpu GL adapter (a software adapter suffices)"]
    fn device_loss_fallback_preserves_adapter_receipt_without_reusing_device() {
        use crate::compute::{Backend, ComputeMode, add_vectors};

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
