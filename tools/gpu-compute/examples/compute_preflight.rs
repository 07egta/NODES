//! Opt-in research preflight. Never creates a device or dispatches user code.
#[path = "compute_preflight/guard.rs"]
mod guard;
#[path = "../../../src/compute_policy.rs"]
#[allow(dead_code)]
mod compute_policy;

use guard::{BUDGET, Candidate, DeviceClass, Expression, NativeBackend, Plan, arc_name_hint};
use std::time::Instant;

fn validate_shader(expression: &Expression) -> Result<(), String> {
    let source = expression.shader();
    let module = naga::front::wgsl::parse_str(&source)
        .map_err(|error| format!("generated WGSL parse: {error:?}"))?;
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .map_err(|error| format!("generated WGSL validation: {error:?}"))?;
    Ok(())
}

fn inspect(plan: Plan) {
    let windows = cfg!(target_os = "windows");
    let backends = if windows {
        wgpu::Backends::DX12 | wgpu::Backends::VULKAN
    } else {
        wgpu::Backends::VULKAN
    };
    let start = Instant::now();
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends,
        ..Default::default()
    });
    let mut candidates = Vec::new();
    for adapter in instance.enumerate_adapters(backends) {
        let info = adapter.get_info();
        let limits = adapter.limits();
        let caps = adapter.get_downlevel_capabilities();
        let candidate = Candidate {
            vendor: info.vendor,
            arc_name_hint: arc_name_hint(&info.name),
            class: match info.device_type {
                wgpu::DeviceType::IntegratedGpu => DeviceClass::Integrated,
                wgpu::DeviceType::DiscreteGpu => DeviceClass::Discrete,
                _ => DeviceClass::Unsupported,
            },
            backend: match info.backend {
                wgpu::Backend::Dx12 => NativeBackend::Dx12,
                wgpu::Backend::Vulkan => NativeBackend::Vulkan,
                _ => NativeBackend::Unsupported,
            },
            compute: caps.flags.contains(wgpu::DownlevelFlags::COMPUTE_SHADERS),
            max_buffer: limits.max_buffer_size,
            max_storage_binding: u64::from(limits.max_storage_buffer_binding_size),
            max_groups: limits.max_compute_workgroups_per_dimension,
            max_group_x: limits.max_compute_workgroup_size_x,
            max_group_y: limits.max_compute_workgroup_size_y,
            max_group_z: limits.max_compute_workgroup_size_z,
            max_invocations: limits.max_compute_invocations_per_workgroup,
            max_storage_buffers: limits.max_storage_buffers_per_shader_stage,
            max_bind_groups: limits.max_bind_groups,
            max_bindings: limits.max_bindings_per_bind_group,
        };
        let rank = candidate.rank(plan, windows);
        println!("adapter={info:?} limits={candidate:?} admission={rank:?}");
        if let Ok(rank) = rank {
            candidates.push((rank, info.vendor, info.device, info.name, info.driver, info.driver_info));
        }
    }
    candidates.sort();
    let best = candidates.first();
    println!("inventory_wall_ns={} eligible={best:?}", start.elapsed().as_nanos());
    // Discovery alone is not a measured profile. Reuse, rather than replace,
    // the real scheduler's conservative Auto policy.
    let route = route_without_profile(plan, best.is_some(), compute_policy::Mode::Auto);
    println!("auto_route_without_measurement={route:?}; device/dispatch/physical hardware not verified");
}

fn route_without_profile(plan: Plan, available: bool, mode: compute_policy::Mode) -> compute_policy::Route {
    use compute_policy::{Precision, Resources, Workload, choose};
    choose(
        mode,
        Precision::ApproximateValidated,
        Workload {
            kernel_revision: 1,
            adapter_generation: 0,
            elements: plan.count as usize,
            upload_bytes: 2 * plan.binding_bytes,
            download_bytes: plan.binding_bytes,
            cold: true,
        },
        Resources {
            available,
            required_bytes: plan.logical_bytes,
            budget_bytes: BUDGET,
            largest_binding_bytes: plan.binding_bytes,
            // The candidate gate already checked its actual limit.
            max_binding_bytes: plan.binding_bytes,
        },
        None,
    )
}

fn parse_count(raw: &str) -> Result<Plan, String> {
    let count: u64 = raw.parse().map_err(|_| "invalid count".to_owned())?;
    Plan::new(count, BUDGET).map_err(|e| format!("rejected plan: {e:?}"))
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [flag] if flag == "--cpu" => {
            let plan = Plan::new(1, BUDGET).map_err(|e| format!("invalid fixed plan: {e:?}"))?;
            let route = route_without_profile(plan, false, compute_policy::Mode::Cpu);
            println!("CPU-only preflight: route={route:?}; no driver initialized, no shader executed");
        }
        [flag, count] if flag == "--inventory" => {
            inspect(parse_count(count)?);
        }
        [flag, count, source] if flag == "--validate-expression" => {
            let plan = parse_count(count)?;
            // This manual command is the only explicit approval path.
            let start = Instant::now();
            let expression = Expression::parse(source, true)
                .map_err(|e| format!("rejected expression: {e:?}"))?;
            validate_shader(&expression)?;
            println!("static validation passed plan={plan:?} wall_ns={}; execution disabled", start.elapsed().as_nanos());
        }
        _ => {
            return Err("usage: compute_preflight --cpu | --inventory COUNT | --validate-expression COUNT EXPR".to_owned());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_admitted_fixture_is_valid_wgsl() {
        let max = format!("a{}", "+b".repeat(guard::MAX_OPERATIONS));
        for source in ["a", "b", "a + b * 0.5", "(a - b) * 1", "0.000001", &max] {
            let expression = Expression::parse(source, true).unwrap();
            validate_shader(&expression).unwrap();
        }
    }

    #[test]
    fn inventory_does_not_bypass_existing_cpu_policy() {
        use compute_policy::{Mode, Route};
        let plan = Plan::new(65, BUDGET).unwrap();
        assert_eq!(route_without_profile(plan, false, Mode::Auto), Route::CpuUnavailable);
        assert_eq!(route_without_profile(plan, true, Mode::Auto), Route::CpuUnmeasured);
        assert_eq!(route_without_profile(plan, true, Mode::Cpu), Route::CpuForced);
    }

    #[test]
    fn raw_wgsl_never_reaches_naga() {
        let valid_raw_module = "@compute @workgroup_size(1) fn main() {}";
        assert!(naga::front::wgsl::parse_str(valid_raw_module).is_ok());
        assert!(Expression::parse(valid_raw_module, true).is_err());
        assert!(Expression::parse("a+b", false).is_err());
    }
}
