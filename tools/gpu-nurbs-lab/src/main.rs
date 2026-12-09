//! Standalone experiment. Never initialized by the desktop app.
#[allow(dead_code)]
#[path = "../../../src/curve_geometry.rs"]
mod curve_geometry;

use curve_geometry::{NurbsCurve, Point3};
use std::{error::Error, sync::mpsc, time::{Duration, Instant}};
use wgpu::util::DeviceExt;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const SAMPLES: [usize; 3] = [4_096, 65_536, 262_144];
const REPEATS: usize = 7;
const TOLERANCE_MM: f64 = 0.001;
const WAIT: Duration = Duration::from_secs(10);

fn main() -> Result<()> {
    let backend = match std::env::args().nth(1).as_deref() {
        None => wgpu::Backends::VULKAN | wgpu::Backends::DX12,
        Some("--vulkan") => wgpu::Backends::VULKAN,
        Some("--dx12") => wgpu::Backends::DX12,
        _ => return Err("usage: nodes-gpu-nurbs-lab [--vulkan|--dx12]".into()),
    };
    let startup = Instant::now();
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: backend,
        ..Default::default()
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        compatible_surface: None,
        force_fallback_adapter: false,
    }))?;
    let info = adapter.get_info();
    println!("adapter={info:?}");
    if info.device_type == wgpu::DeviceType::Cpu {
        return Err("software adapter is not hardware GPU evidence".into());
    }
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("NODES preview curve"),
        source: wgpu::ShaderSource::Wgsl(include_str!("nurbs.wgsl").into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("NODES preview curve"),
        layout: None,
        module: &shader,
        entry_point: Some("evaluate"),
        compilation_options: Default::default(),
        cache: None,
    });
    if let Some(error) = pollster::block_on(device.pop_error_scope()) {
        return Err(format!("shader/pipeline validation: {error}").into());
    }
    println!("device_pipeline_init_ms={:.3}", startup.elapsed().as_secs_f64() * 1000.);

    // Translated rational cubic with a repeated interior knot; evaluate in local
    // f32 coordinates and restore the original origin in f64 on readback.
    let origin = [1e8, -1e8, 2e8];
    let controls: Vec<Point3> = (0..8)
        .map(|i| {
            let x = i as f64;
            [origin[0] + 8. * x, origin[1] + 20. * x.sin(), origin[2] + 4. * x.cos()]
        })
        .collect();
    let weights = vec![1., 0.5, 2., 1.5, 0.75, 1., 1.25, 2.];
    let knots = vec![0., 0., 0., 0., 0.25, 0.5, 0.5, 0.75, 1., 1., 1., 1.];
    let curve = NurbsCurve::new(3, controls.clone(), weights, knots.clone())?;
    let normalized_weights = curve.weights();
    let homogeneous: Vec<[f32; 4]> = controls.iter().zip(normalized_weights)
        .map(|(p, w)| [
            ((p[0] - origin[0]) * w) as f32,
            ((p[1] - origin[1]) * w) as f32,
            ((p[2] - origin[2]) * w) as f32,
            w as f32,
        ])
        .collect();
    let knots32: Vec<f32> = knots.iter().map(|&x| x as f32).collect();
    // Reject distinct native knots that collapse during conversion. The lab
    // uses a fixed normalized fixture; arbitrary model data is not accepted.
    if knots.windows(2).zip(knots32.windows(2))
        .any(|(a, b)| a[0] < a[1] && b[0] >= b[1])
    {
        return Err("f32 knot conversion collapsed a span".into());
    }

    for count in SAMPLES {
        let mut parameters: Vec<f32> = (0..count)
            .map(|i| i as f32 / (count - 1) as f32)
            .collect();
        // Include exact knots/endpoints; retain count and deterministic order.
        parameters[..5].copy_from_slice(&[0., 0.25, 0.5, 0.75, 1.]);
        let allocation_start = Instant::now();
        let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("homogeneous controls"),
            contents: bytemuck::cast_slice(&homogeneous),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let knot_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("knots"),
            contents: bytemuck::cast_slice(&knots32),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let config = [3u32, 8, count as u32, 0];
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("config"),
            contents: bytemuck::cast_slice(&config),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let parameters_buffer = buffer(&device, count as u64 * 4,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
        let size = count as u64 * 16;
        let output = buffer(&device, size, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
        let readback = buffer(&device, size, wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("preview bindings"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: input.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: knot_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: parameters_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: output.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: uniform.as_entire_binding() },
            ],
        });
        let allocation = allocation_start.elapsed();
        let gpu = || -> Result<Vec<Point3>> {
            queue.write_buffer(&parameters_buffer, 0, bytemuck::cast_slice(&parameters));
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &bind_group, &[]);
                pass.dispatch_workgroups((count as u32).div_ceil(64), 1, 1);
            }
            encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, size);
            let submission = queue.submit([encoder.finish()]);
            let slice = readback.slice(..);
            let (send, receive) = mpsc::sync_channel(1);
            slice.map_async(wgpu::MapMode::Read, move |result| { let _ = send.send(result); });
            device.poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(WAIT),
            })?;
            receive.recv_timeout(WAIT)??;
            let bytes = slice.get_mapped_range();
            let points = bytes.chunks_exact(16).map(|bytes| {
                let p: [f32; 4] = bytemuck::pod_read_unaligned(bytes);
                if p[3] <= 0. || p.iter().any(|x| !x.is_finite()) {
                    return Err("invalid homogeneous result");
                }
                Ok(std::array::from_fn(|axis| origin[axis] + f64::from(p[axis])))
            }).collect::<std::result::Result<Vec<Point3>, _>>();
            drop(bytes);
            readback.unmap();
            Ok(points?)
        };
        let cpu = || -> Result<Vec<Point3>> {
            Ok(parameters.iter().map(|&t| curve.point(f64::from(t)))
                .collect::<std::result::Result<Vec<_>, _>>()?)
        };

        let _ = cpu()?;
        let _ = gpu()?;
        let mut cpu_times = Vec::new();
        let mut gpu_times = Vec::new();
        let mut max_error = 0.0_f64;
        let mut squared_error = 0.0_f64;
        for iteration in 0..REPEATS {
            let mut measure_cpu = || -> Result<Vec<Point3>> {
                let start = Instant::now();
                let value = cpu()?;
                cpu_times.push(start.elapsed().as_secs_f64() * 1000.);
                Ok(value)
            };
            let mut measure_gpu = || -> Result<Vec<Point3>> {
                let start = Instant::now();
                let value = gpu()?;
                gpu_times.push(start.elapsed().as_secs_f64() * 1000.);
                Ok(value)
            };
            let (reference, approximate) = if iteration % 2 == 0 {
                (measure_cpu()?, measure_gpu()?)
            } else {
                let approximate = measure_gpu()?;
                (measure_cpu()?, approximate)
            };
            if reference.len() != approximate.len() {
                return Err("readback length mismatch".into());
            }
            for (a, b) in reference.iter().zip(&approximate) {
                let error = (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2]);
                if !error.is_finite() || error > TOLERANCE_MM {
                    return Err(format!("preview error {error} exceeds {TOLERANCE_MM} mm").into());
                }
                max_error = max_error.max(error);
                squared_error += error * error;
            }
        }
        let rms = (squared_error / (count * REPEATS) as f64).sqrt();
        let cpu_median = median(&cpu_times);
        let gpu_median = median(&gpu_times);
        let logical_buffers = 36 * count + homogeneous.len() * 16 + knots32.len() * 4 + 16;
        println!("count={count} cpu_ms={cpu_times:?} gpu_ms={gpu_times:?}");
        println!("cpu_median_ms={cpu_median:.3} gpu_median_ms={gpu_median:.3} max_error_mm={max_error:.9} rms_error_mm={rms:.9} allocation_ms={:.3} logical_gpu_buffers_bytes={logical_buffers}", allocation.as_secs_f64() * 1000.);
    }
    Ok(())
}

fn buffer(device: &wgpu::Device, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage, mapped_at_creation: false })
}

fn median(values: &[f64]) -> f64 {
    let mut values = values.to_vec();
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}
