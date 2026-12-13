//! Opt-in, read-only diagnostics for the main branch's GL compute path.
//! No GPU is initialized by --mock or by the fixture tests.
use nodes::compute::{self, AcceleratorFailure as Failure, ComputeMode, Vector, VectorAccelerator};
use nodes::compute_policy::{self, Mode, Precision, Resources, Workload};
use nodes::compute_wgpu::WgpuVectorAccelerator;
use serde_json::{Value, json};
use std::future::Future;
use std::sync::atomic::AtomicBool;
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};

const SOURCE: Option<&str> = option_env!("NODES_DIAGNOSTIC_SOURCE_SHA");
const WORKGROUP: u64 = 64;
const PADDED_VECTOR_BYTES: u64 = 16;

fn adapter_identity(info: &wgpu::AdapterInfo) -> Value {
    let class = match info.device_type {
        wgpu::DeviceType::IntegratedGpu => "integrated_gpu_reported",
        wgpu::DeviceType::DiscreteGpu => "discrete_gpu_reported",
        wgpu::DeviceType::Cpu => "cpu_adapter_reported",
        wgpu::DeviceType::VirtualGpu => "virtual_gpu_reported",
        wgpu::DeviceType::Other => "unknown",
    };
    json!({
        "name": info.name,
        "vendor_id_raw": info.vendor,
        "device_id_raw": info.device,
        "intel_vendor_id": info.vendor == 0x8086,
        "intel_name_hint": info.name.to_ascii_lowercase().contains("intel"),
        "arc_name_hint": info.name.to_ascii_lowercase().contains("arc"),
        "backend": info.backend.to_str(),
        "device_class": class,
        "driver": (!info.driver.is_empty()).then_some(info.driver.as_str()),
        "driver_info": (!info.driver_info.is_empty()).then_some(info.driver_info.as_str()),
    })
}

fn limits_report(limits: &wgpu::Limits) -> Value {
    json!({
        "max_buffer_size_bytes": limits.max_buffer_size,
        "max_storage_buffer_binding_size_bytes": limits.max_storage_buffer_binding_size,
        "max_uniform_buffer_binding_size_bytes": limits.max_uniform_buffer_binding_size,
        "max_storage_buffers_per_shader_stage": limits.max_storage_buffers_per_shader_stage,
        "max_storage_textures_per_shader_stage": limits.max_storage_textures_per_shader_stage,
        "max_compute_workgroup_storage_size_bytes": limits.max_compute_workgroup_storage_size,
        "max_compute_invocations_per_workgroup": limits.max_compute_invocations_per_workgroup,
        "max_compute_workgroup_size": [
            limits.max_compute_workgroup_size_x,
            limits.max_compute_workgroup_size_y,
            limits.max_compute_workgroup_size_z,
        ],
        "max_compute_workgroups_per_dimension": limits.max_compute_workgroups_per_dimension,
        "max_texture_dimension_2d": limits.max_texture_dimension_2d,
        "max_texture_dimension_3d": limits.max_texture_dimension_3d,
        "max_texture_array_layers": limits.max_texture_array_layers,
        "max_color_attachments": limits.max_color_attachments,
        "max_color_attachment_bytes_per_sample": limits.max_color_attachment_bytes_per_sample,
        "max_vertex_buffers": limits.max_vertex_buffers,
        "max_vertex_attributes": limits.max_vertex_attributes,
        "max_vertex_buffer_array_stride": limits.max_vertex_buffer_array_stride,
        "max_sampled_textures_per_shader_stage": limits.max_sampled_textures_per_shader_stage,
        "max_bind_groups": limits.max_bind_groups,
        "min_storage_buffer_offset_alignment_bytes": limits.min_storage_buffer_offset_alignment,
    })
}

// The current production WGSL uses three storage bindings, padded vec4<f32>
// elements and 64-wide dispatches. These are per-buffer/dispatch ceilings,
// not a memory budget, an allocation guarantee, or a renderer admission rule.
fn vector_ceiling(limits: &wgpu::Limits, compute_shaders: bool) -> u64 {
    if !compute_shaders
        || u64::from(limits.max_compute_invocations_per_workgroup) < WORKGROUP
        || u64::from(limits.max_compute_workgroup_size_x) < WORKGROUP
        || limits.max_compute_workgroup_size_y == 0
        || limits.max_compute_workgroup_size_z == 0
        || limits.max_storage_buffers_per_shader_stage < 3
        || limits.max_bind_groups == 0
        || limits.max_bindings_per_bind_group < 3
    {
        return 0;
    }
    (compute::MAX_VECTOR_COUNT as u64)
        .min(limits.max_buffer_size / PADDED_VECTOR_BYTES)
        .min(limits.max_storage_buffer_binding_size / PADDED_VECTOR_BYTES)
        .min(u64::from(limits.max_compute_workgroups_per_dimension) * WORKGROUP)
}

fn capability_report(
    features: wgpu::Features,
    limits: &wgpu::Limits,
    downlevel: &wgpu::DownlevelCapabilities,
) -> Value {
    let requested = wgpu::Limits::downlevel_defaults();
    let mut missing = Vec::new();
    requested.check_limits_with_fail_fn(limits, false, |name, required, offered| {
        missing.push(json!({"limit": name, "requested": required, "reported": offered}));
    });
    let compute_shaders = downlevel
        .flags
        .contains(wgpu::DownlevelFlags::COMPUTE_SHADERS);
    let adapter_ceiling = vector_ceiling(limits, compute_shaders);
    let requested_ceiling = if missing.is_empty() {
        vector_ceiling(&requested, compute_shaders).min(adapter_ceiling)
    } else {
        0
    };
    let mut names: Vec<_> = features.iter_names().map(|(name, _)| name).collect();
    names.sort_unstable();
    json!({
        "available_features": names,
        "available_features_debug": format!("{features:?}"),
        "downlevel_flags": format!("{:?}", downlevel.flags),
        "shader_model": format!("{:?}", downlevel.shader_model),
        "webgpu_compliant": downlevel.is_webgpu_compliant(),
        "compute_shaders": compute_shaders,
        "adapter_limits": limits_report(limits),
        "production_requested_limits": limits_report(&requested),
        "production_requested_optional_features": [],
        "production_limit_mismatches": missing,
        "adapter_vector_ceiling": adapter_ceiling,
        "production_requested_vector_ceiling": requested_ceiling,
        "device_limits_measured": false,
        "surface_presentation_tested": false,
        "desktop_glow_renderer_tested": false,
    })
}

fn adapter_report(adapter: &wgpu::Adapter) -> Value {
    let formats: Vec<_> = [
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Depth24Plus,
        wgpu::TextureFormat::R32Uint,
    ]
    .into_iter()
    .map(|format| {
        let caps = adapter.get_texture_format_features(format);
        json!({
            "format": format!("{format:?}"),
            "allowed_usages": format!("{:?}", caps.allowed_usages),
            "flags": format!("{:?}", caps.flags),
        })
    })
    .collect();
    json!({
        "identity": adapter_identity(&adapter.get_info()),
        "capabilities": capability_report(
            adapter.features(),
            &adapter.limits(),
            &adapter.get_downlevel_capabilities(),
        ),
        "texture_format_capabilities": formats,
    })
}

fn result_report(result: Result<compute::VectorResult, compute::ComputeError>) -> Value {
    match result {
        Ok(result) => json!({
            "backend": format!("{:?}", result.backend),
            "values": result.values,
        }),
        Err(error) => json!({"error": format!("{error:?}"), "values": null}),
    }
}

// A deadline for pending futures is not a driver hang watchdog. The calling
// process must be supervised for synchronous driver stalls.
fn wait_for<T>(future: impl Future<Output = T>) -> Option<T> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut future = std::pin::pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if Instant::now() >= deadline {
            return None;
        }
        if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return Some(value);
        }
        thread::sleep(Duration::from_millis(2));
    }
}

fn runtime_report() -> Value {
    let enabled = wgpu::Instance::enabled_backend_features();
    let (inventory, selection) = if enabled.contains(wgpu::Backends::GL) {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::GL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let inventory: Vec<_> = wait_for(instance.enumerate_adapters(wgpu::Backends::GL))
            .unwrap_or_default()
            .iter()
            .map(adapter_report)
            .collect();
        let selection =
            match wait_for(instance.request_adapter(&wgpu::RequestAdapterOptions::default())) {
                Some(Ok(adapter)) => {
                    json!({"status": "selected", "adapter": adapter_report(&adapter)})
                }
                Some(Err(error)) => json!({"status": "unavailable", "detail": error.to_string()}),
                None => json!({"status": "timeout"}),
            };
        (inventory, selection)
    } else {
        (Vec::new(), json!({"status": "backend_not_compiled"}))
    };
    // The real production accelerator independently selects its own adapter.
    // Keep its receipt separate; enumeration/default selection are not proof
    // that this execution used the same physical GPU or a hardware GPU.
    let mut accelerator = WgpuVectorAccelerator::default();
    let compiled_gl = enabled.contains(wgpu::Backends::GL);
    let smoke = compute::add_vectors(
        &[[1.0, 2.0, 3.0]],
        &[[4.0, 5.0, 6.0]],
        ComputeMode::PreferAccelerator,
        if compiled_gl {
            Some(&mut accelerator)
        } else {
            None
        },
        &AtomicBool::new(false),
    );
    json!({
        "schema_version": 1,
        "evidence": "runtime_probe",
        "declared_source_sha": SOURCE,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "compiled_backends": format!("{enabled:?}"),
        "production_backend": "gl",
        "inventory_scope": "wgpu_gl_only_not_os_gpu_inventory",
        "enumerated_adapters": inventory,
        "default_adapter_probe": selection,
        "production_vector_smoke": {
            "accelerator_attempted": compiled_gl,
            "result": result_report(smoke),
            "adapter": accelerator.adapter_info().map(adapter_identity),
        },
        "physical_intel_arc_confirmed": false,
        "system_ram_measured": false,
        "rendering_or_performance_measured": false,
    })
}

struct MockAccelerator {
    outcome: Result<Vec<Vector>, Failure>,
    calls: usize,
}

impl VectorAccelerator for MockAccelerator {
    fn add(
        &mut self,
        _lhs: &[Vector],
        _rhs: &[Vector],
        _cancel: &AtomicBool,
    ) -> Result<Vec<Vector>, Failure> {
        self.calls += 1;
        self.outcome.clone()
    }
}

fn mock_case(outcome: Result<Vec<Vector>, Failure>, mode: ComputeMode, cancelled: bool) -> Value {
    let mut mock = MockAccelerator { outcome, calls: 0 };
    let result = compute::add_vectors(
        &[[1.0, 2.0, 3.0]],
        &[[4.0, 5.0, 6.0]],
        mode,
        Some(&mut mock),
        &AtomicBool::new(cancelled),
    );
    json!({"result": result_report(result), "accelerator_calls": mock.calls})
}

fn mock_report() -> Value {
    let integrated = wgpu::AdapterInfo {
        name: "Intel Arc (synthetic fixture)".into(),
        vendor: 0x8086,
        device: 0,
        device_type: wgpu::DeviceType::IntegratedGpu,
        driver: "fixture driver".into(),
        driver_info: "not a measured driver version".into(),
        ..wgpu::AdapterInfo::new(wgpu::DeviceType::IntegratedGpu, wgpu::Backend::Gl)
    };
    let software = wgpu::AdapterInfo {
        name: "Synthetic CPU adapter".into(),
        vendor: 0,
        device: 0,
        device_type: wgpu::DeviceType::Cpu,
        driver: String::new(),
        driver_info: String::new(),
        ..wgpu::AdapterInfo::new(wgpu::DeviceType::Cpu, wgpu::Backend::Gl)
    };
    let limits = wgpu::Limits::downlevel_defaults();
    let constrained = wgpu::Limits {
        max_storage_buffer_binding_size: 16 * 32,
        max_compute_workgroups_per_dimension: 1,
        ..limits.clone()
    };
    let downlevel = wgpu::DownlevelCapabilities::default();
    let no_compute = wgpu::DownlevelCapabilities {
        flags: wgpu::DownlevelFlags::empty(),
        ..downlevel.clone()
    };
    let mut failures = serde_json::Map::new();
    for failure in [
        Failure::Unavailable,
        Failure::DeviceLost,
        Failure::ResourceLimit,
        Failure::Dispatch,
        Failure::Readback,
        Failure::InvalidOutput,
    ] {
        failures.insert(
            format!("{failure:?}"),
            mock_case(Err(failure), ComputeMode::PreferAccelerator, false),
        );
    }
    let workload = Workload {
        kernel_revision: 1,
        adapter_generation: 1,
        elements: 1,
        upload_bytes: 32,
        download_bytes: 16,
        cold: true,
    };
    let resources = Resources {
        available: true,
        required_bytes: 64,
        budget_bytes: 64,
        largest_binding_bytes: 16,
        max_binding_bytes: 16,
    };
    let auto = compute_policy::choose(
        Mode::Auto,
        Precision::ApproximateValidated,
        workload,
        resources,
        None,
    );
    let exact = compute_policy::choose(
        Mode::PreferGpu,
        Precision::ExactCad,
        workload,
        resources,
        None,
    );
    let unavailable = compute::add_vectors(
        &[[1.0, 2.0, 3.0]],
        &[[4.0, 5.0, 6.0]],
        ComputeMode::PreferAccelerator,
        None,
        &AtomicBool::new(false),
    );
    json!({
        "schema_version": 1,
        "evidence": "synthetic_mock",
        "declared_source_sha": SOURCE,
        "physical_intel_arc_confirmed": false,
        "system_ram_measured": false,
        "rendering_or_performance_measured": false,
        "adapters": {
            "intel_fixture": {
                "identity": adapter_identity(&integrated),
                "capabilities": capability_report(wgpu::Features::SHADER_F16, &limits, &downlevel),
            },
            "limited_fixture": {
                "capabilities": capability_report(wgpu::Features::empty(), &constrained, &downlevel),
            },
            "software_fixture": {
                "identity": adapter_identity(&software),
                "capabilities": capability_report(wgpu::Features::empty(), &limits, &no_compute),
            },
        },
        "vector_cases": {
            "forced_cpu": mock_case(Err(Failure::Dispatch), ComputeMode::CpuOnly, false),
            "absent_adapter": result_report(unavailable),
            "verified": mock_case(Ok(vec![[5.0, 7.0, 9.0]]), ComputeMode::PreferAccelerator, false),
            "wrong_output": mock_case(Ok(vec![[0.0; 3]]), ComputeMode::PreferAccelerator, false),
            "cancelled": mock_case(Err(Failure::Dispatch), ComputeMode::PreferAccelerator, true),
            "failures": failures,
        },
        "policy_cases": {
            "auto_without_profile": format!("{auto:?}"),
            "exact_cad": format!("{exact:?}"),
        },
    })
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let report = match args.as_slice() {
        [mode] if mode == "--mock" => mock_report(),
        [mode] if mode == "--probe" => runtime_report(),
        _ => {
            eprintln!("Usage: laptop_gpu_diagnostics --mock | --probe");
            std::process::exit(2);
        }
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&report).expect("diagnostic JSON")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vector_ceiling_is_bounded_by_each_limit() {
        let limits = wgpu::Limits::downlevel_defaults();
        assert_eq!(vector_ceiling(&limits, true), 262_144);
        assert_eq!(vector_ceiling(&limits, false), 0);
        for (changed, expected) in [
            (
                wgpu::Limits {
                    max_buffer_size: 31,
                    ..limits.clone()
                },
                1,
            ),
            (
                wgpu::Limits {
                    max_storage_buffer_binding_size: 511,
                    ..limits.clone()
                },
                31,
            ),
            (
                wgpu::Limits {
                    max_compute_workgroups_per_dimension: 2,
                    ..limits.clone()
                },
                128,
            ),
            (
                wgpu::Limits {
                    max_compute_workgroup_size_x: 63,
                    ..limits.clone()
                },
                0,
            ),
            (
                wgpu::Limits {
                    max_storage_buffers_per_shader_stage: 2,
                    ..limits.clone()
                },
                0,
            ),
        ] {
            assert_eq!(vector_ceiling(&changed, true), expected);
        }
    }

    #[test]
    fn mock_capabilities_are_not_hardware_evidence() {
        let report = mock_report();
        assert_eq!(report["evidence"], "synthetic_mock");
        assert_eq!(report["physical_intel_arc_confirmed"], false);
        assert_eq!(report["system_ram_measured"], false);
        let adapters = &report["adapters"];
        let intel = &adapters["intel_fixture"];
        assert_eq!(intel["identity"]["intel_vendor_id"], true);
        assert_eq!(intel["identity"]["arc_name_hint"], true);
        assert!(
            intel["capabilities"]["available_features"]
                .as_array()
                .unwrap()
                .contains(&json!("SHADER_F16"))
        );
        let limited = &adapters["limited_fixture"]["capabilities"];
        assert_eq!(limited["adapter_vector_ceiling"], 32);
        assert_eq!(limited["production_requested_vector_ceiling"], 0);
        assert!(
            !limited["production_limit_mismatches"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        let software = &adapters["software_fixture"];
        assert_eq!(software["identity"]["device_class"], "cpu_adapter_reported");
        assert!(software["identity"]["driver"].is_null());
        assert!(software["identity"]["driver_info"].is_null());
        assert_eq!(software["capabilities"]["adapter_vector_ceiling"], 0);
    }

    #[test]
    fn fallback_receipts_reuse_existing_compute_contract() {
        let report = mock_report();
        let cases = &report["vector_cases"];
        assert_eq!(cases["forced_cpu"]["result"]["backend"], "CpuForced");
        assert_eq!(cases["forced_cpu"]["accelerator_calls"], 0);
        assert_eq!(cases["absent_adapter"]["backend"], "CpuUnavailable");
        assert_eq!(
            cases["verified"]["result"]["backend"],
            "AcceleratorVerified"
        );
        assert_eq!(
            cases["wrong_output"]["result"]["backend"],
            "CpuFallback(InvalidOutput)"
        );
        assert_eq!(cases["cancelled"]["result"]["error"], "Cancelled");
        assert!(cases["cancelled"]["result"]["values"].is_null());
        assert_eq!(cases["cancelled"]["accelerator_calls"], 0);
        for reason in [
            "Unavailable",
            "DeviceLost",
            "ResourceLimit",
            "Dispatch",
            "Readback",
            "InvalidOutput",
        ] {
            let case = &cases["failures"][reason];
            assert_eq!(
                case["result"]["backend"],
                json!(format!("CpuFallback({reason})"))
            );
            assert_eq!(case["result"]["values"], json!([[5.0, 7.0, 9.0]]));
            assert_eq!(case["accelerator_calls"], 1);
        }
        assert_eq!(
            report["policy_cases"]["auto_without_profile"],
            "CpuUnmeasured"
        );
        assert_eq!(report["policy_cases"]["exact_cad"], "CpuPrecision");
    }
}
