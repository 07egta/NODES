//! Opt-in native hardware receipt. No arbitrary WGSL, no GUI or graph edits.
//! Parent supervises each bounded child; only successful exit is acceptance.

#[path = "../../../src/compute_policy.rs"]
pub mod compute_policy;
pub use nodes_gpu_compute::compute;
#[path = "hybrid_compute_receipt/preset.rs"]
mod preset;

use compute_policy::{Mode, Precision, Profile, Resources, Route, Workload, choose};
use nodes_gpu_compute::{Backend, GpuEngine, Packed, Tolerance, execute};
use preset::Preset;
use std::{
    io::{self, Write},
    process::{Child, Command, ExitStatus},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const COUNTS: [usize; 6] = [1, 63, 64, 65, 4096, 65536];
const WARM_SAMPLES: usize = 5;
const BUDGET: u64 = 8 * 1024 * 1024;
const WORKER_LIMIT: Duration = Duration::from_secs(45);
const COOPERATIVE_LIMIT: Duration = Duration::from_secs(35);
const TOLERANCE: Tolerance = Tolerance {
    absolute: 2e-4,
    relative: 1e-5,
};
const HEADER: &str = "mode,adapter,device_type,backend,driver,driver_info,vendor_id,device_id,init_status,preset,count,phase,pair,cpu_only_wall_ns,cpu_reference_ns,gpu_dispatch_readback_ns,validation_ns,gpu_attempt_end_to_end_ns,init_ns,cold_init_plus_attempt_ns,actual_backend,independent_max_abs_error,logical_buffer_bytes,budget_bytes,successful_upload_payload_bytes,successful_download_payload_bytes,auto_route";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Cpu,
    Dx12,
    Vulkan,
}

impl Target {
    fn flag(self) -> &'static str {
        match self {
            Self::Cpu => "--cpu",
            Self::Dx12 => "--dx12",
            Self::Vulkan => "--vulkan",
        }
    }

    fn backends(self) -> Option<wgpu::Backends> {
        match self {
            Self::Cpu => None,
            Self::Dx12 => Some(wgpu::Backends::DX12),
            Self::Vulkan => Some(wgpu::Backends::VULKAN),
        }
    }
}

struct Options {
    target: Target,
    preset: Preset,
    user_source: Option<String>,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, String> {
        let target = match args.first().map(String::as_str) {
            None | Some("--cpu") => Target::Cpu,
            Some("--dx12") => Target::Dx12,
            Some("--vulkan") => Target::Vulkan,
            _ => return Err("expected --cpu, --dx12, or --vulkan".into()),
        };
        let user_source = match args {
            [] | [_] => None,
            [_, allow, flag, source] if allow == "--allow-user-preset" && flag == "--preset" => {
                Some(source.clone())
            }
            _ => return Err("usage: hybrid_compute_receipt [--cpu|--dx12|--vulkan] [--allow-user-preset --preset <12 comma-separated coefficients>]".into()),
        };
        let preset = match &user_source {
            Some(source) => Preset::parse(source, true).map_err(str::to_owned)?,
            None => Preset::default(),
        };
        Ok(Self { target, preset, user_source })
    }
}

fn validate_count(count: usize) -> Result<(), String> {
    if !COUNTS.contains(&count) || count > nodes_gpu_compute::MAX_COUNT {
        return Err("count outside fixed benchmark fixtures".into());
    }
    let bytes = (count as u64)
        .checked_mul(64)
        .and_then(|n| n.checked_add(64))
        .ok_or("logical size overflow")?;
    if bytes > BUDGET {
        return Err("logical buffer budget exceeded".into());
    }
    Ok(())
}

fn fixture(count: usize) -> (Vec<Packed>, Vec<Packed>) {
    let a = (0..count)
        .map(|i| {
            [
                (i % 127) as f32 * 0.25 - 16.0,
                (i % 83) as f32 * 0.5 - 20.0,
                (i % 53) as f32 * 0.125 - 3.0,
                0.0,
            ]
        })
        .collect();
    (a, vec![[0.0; 4]; count])
}

#[derive(Clone, Copy)]
struct Sample {
    backend: Backend,
    wall: Duration,
    reference: Duration,
    dispatch: Option<Duration>,
    validation: Option<Duration>,
    error: f64,
    bytes: u64,
}

fn sample(
    preset: Preset,
    a: &[Packed],
    b: &[Packed],
    gpu: Option<&mut GpuEngine>,
    cancel: &AtomicBool,
) -> Result<Sample, String> {
    let start = Instant::now();
    let report = execute(preset.operation(), a, b, TOLERANCE, gpu, cancel)
        .map_err(|e| format!("execution failed: {e:?}"))?;
    let wall = start.elapsed();
    // The independent scalar audit is intentionally outside measured wall time.
    let error = preset.audit(a, &report.values).map_err(str::to_owned)?;
    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled before publishing sample".into());
    }
    Ok(Sample {
        backend: report.backend,
        wall,
        reference: report.cpu_wall,
        dispatch: report.gpu_wall,
        validation: report.validation_wall,
        error,
        bytes: report.gpu_buffer_bytes,
    })
}

#[derive(Clone, Copy)]
struct Pair {
    cpu: Sample,
    gpu: Option<Sample>,
}

fn gpu_failed(gpu: Option<Sample>) -> bool {
    gpu.is_some_and(|result| result.backend != Backend::GpuVerified)
}

fn median(mut values: [Duration; WARM_SAMPLES]) -> Duration {
    values.sort_unstable();
    values[WARM_SAMPLES / 2]
}

/// Reuse the desktop policy verbatim. Only all-verified warm pairs may form
/// a profile. This is a receipt, not an installed graph routing profile.
fn measured_route(
    target: Target,
    count: usize,
    available: bool,
    pairs: &[Pair],
) -> Route {
    let workload = Workload {
        kernel_revision: 1,
        adapter_generation: 1, // process-local, never persisted or reused
        elements: count,
        upload_bytes: count as u64 * 32 + 64,
        download_bytes: count as u64 * 16,
        cold: false,
    };
    let profile = if pairs.len() == WARM_SAMPLES
        && pairs.iter().all(|p| {
            p.gpu.is_some_and(|g| g.backend == Backend::GpuVerified)
                && p.cpu.backend == Backend::Cpu
        })
    {
        let cpu = std::array::from_fn(|i| pairs[i].cpu.wall);
        let gpu = std::array::from_fn(|i| pairs[i].gpu.expect("verified above").wall);
        Some(Profile {
            workload,
            samples: WARM_SAMPLES as u32,
            cpu_wall: median(cpu),
            gpu_wall: median(gpu),
        })
    } else {
        None
    };
    let binding = count as u64 * 16;
    choose(
        if target == Target::Cpu { Mode::Cpu } else { Mode::Auto },
        Precision::ApproximateValidated,
        workload,
        Resources {
            available,
            required_bytes: count as u64 * 64 + 64,
            budget_bytes: BUDGET,
            largest_binding_bytes: binding,
            // Successful creation establishes this lower bound, NOT the
            // device's actual maximum. No profile exists on failure.
            max_binding_bytes: if available { binding } else { 0 },
        },
        profile,
    )
}

fn csv_field(value: &str) -> String {
    let single_line = value.replace('\r', "\\r").replace('\n', "\\n");
    format!("\"{}\"", single_line.replace('"', "\"\""))
}

fn ns(value: Option<Duration>) -> String {
    value.map_or_else(String::new, |d| d.as_nanos().to_string())
}

fn receipt(
    options: &Options,
    count: usize,
    info: Option<&wgpu::AdapterInfo>,
    init_status: &str,
    init: Option<Duration>,
    pairs: &[Pair],
    route: Route,
) -> io::Result<()> {
    let mut output = io::stdout().lock();
    for (index, pair) in pairs.iter().enumerate() {
        let gpu = pair.gpu;
        let published = gpu.unwrap_or(pair.cpu);
        let successful = gpu.is_some_and(|g| g.backend == Backend::GpuVerified);
        let cold = index == 0;
        let row = [
            options.target.flag().to_owned(),
            info.map_or_else(String::new, |i| i.name.clone()),
            info.map_or_else(String::new, |i| format!("{:?}", i.device_type)),
            info.map_or_else(String::new, |i| format!("{:?}", i.backend)),
            info.map_or_else(String::new, |i| i.driver.clone()),
            info.map_or_else(String::new, |i| i.driver_info.clone()),
            info.map_or_else(String::new, |i| i.vendor.to_string()),
            info.map_or_else(String::new, |i| i.device.to_string()),
            init_status.to_owned(),
            format!("{:?}", options.preset),
            count.to_string(),
            if cold { "cold" } else { "warm" }.to_owned(),
            index.to_string(),
            ns(Some(pair.cpu.wall)),
            ns(Some(published.reference)),
            ns(gpu.and_then(|g| g.dispatch)),
            ns(gpu.and_then(|g| g.validation)),
            ns(gpu.map(|g| g.wall)),
            ns(if cold { init } else { None }),
            ns(if cold { init.zip(gpu).map(|(a, b)| a + b.wall) } else { None }),
            format!("{:?}", published.backend),
            published.error.to_string(),
            published.bytes.to_string(),
            BUDGET.to_string(),
            if successful { (count as u64 * 32 + 64).to_string() } else { String::new() },
            if successful { (count as u64 * 16).to_string() } else { String::new() },
            format!("{route:?}"),
        ];
        let line = row.iter().map(|v| csv_field(v)).collect::<Vec<_>>().join(",");
        writeln!(output, "{line}")?;
    }
    output.flush()
}

/// A cooperative deadline first, then the parent watchdog as a separate
/// containment layer. Neither can promise to preempt a submitted GPU command.
fn with_deadline<T>(
    limit: Duration,
    work: impl FnOnce(&AtomicBool) -> Result<T, String>,
) -> Result<T, String> {
    let cancel = AtomicBool::new(false);
    let start = Instant::now();
    thread::scope(|scope| {
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let flag = &cancel;
        let monitor = thread::Builder::new()
            .spawn_scoped(scope, move || {
                if let Err(mpsc::RecvTimeoutError::Timeout) = done_rx.recv_timeout(limit.saturating_sub(start.elapsed())) {
                    flag.store(true, Ordering::Relaxed);
                }
            })
            .map_err(|e| format!("deadline monitor spawn failed: {e}"))?;
        let result = work(&cancel);
        drop(done_tx);
        monitor.join().map_err(|_| "deadline monitor panicked")?;
        if cancel.load(Ordering::Relaxed) || start.elapsed() >= limit {
            return Err("cooperative worker deadline exceeded".into());
        }
        result
    })
}

fn run_worker(options: &Options, count: usize) -> Result<(), String> {
    validate_count(count)?;
    with_deadline(COOPERATIVE_LIMIT, |cancel| run_worker_inner(options, count, cancel))
}

fn run_worker_inner(options: &Options, count: usize, cancel: &AtomicBool) -> Result<(), String> {
    let (a, b) = fixture(count);
    // Cold CPU baseline precedes GPU initialization.
    let cold_cpu = sample(options.preset, &a, &b, None, cancel)?;
    let mut init_status = String::from("cpu_requested");
    let mut init = None;
    let mut info = None;
    let mut gpu = None;
    if let Some(backends) = options.target.backends() {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled before adapter initialization".into());
        }
        let start = Instant::now();
        let result = GpuEngine::new(backends, count, BUDGET);
        init = Some(start.elapsed());
        match result {
            Ok(engine) => {
                let adapter = engine.adapter_info().clone();
                if matches!(
                    adapter.device_type,
                    wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
                ) {
                    init_status = "hardware_class_adapter".into();
                    gpu = Some(engine);
                } else {
                    init_status = "non_hardware_class_adapter_rejected".into();
                }
                info = Some(adapter);
            }
            Err(error) => init_status = format!("init_failed:{error:?}"),
        }
    }
    let cold_gpu = gpu
        .as_mut()
        .map(|g| sample(options.preset, &a, &b, Some(g), cancel))
        .transpose()?;
    if gpu_failed(cold_gpu) {
        gpu = None; // Do not retry a failed/possibly retired device.
    }
    let mut pairs = Vec::with_capacity(WARM_SAMPLES + 1);
    pairs.push(Pair { cpu: cold_cpu, gpu: cold_gpu });
    for index in 1..=WARM_SAMPLES {
        // Alternate execution order to reduce systematic warm-pair bias.
        let (cpu, accelerated) = if index % 2 == 0 {
            let accelerated = gpu
                .as_mut()
                .map(|g| sample(options.preset, &a, &b, Some(g), cancel))
                .transpose()?;
            let cpu = sample(options.preset, &a, &b, None, cancel)?;
            (cpu, accelerated)
        } else {
            let cpu = sample(options.preset, &a, &b, None, cancel)?;
            let accelerated = gpu
                .as_mut()
                .map(|g| sample(options.preset, &a, &b, Some(g), cancel))
                .transpose()?;
            (cpu, accelerated)
        };
        if gpu_failed(accelerated) {
            gpu = None;
        }
        pairs.push(Pair { cpu, gpu: accelerated });
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled before publishing receipt".into());
    }
    let route = measured_route(options.target, count, gpu.is_some(), &pairs[1..]);
    receipt(options, count, info.as_ref(), &init_status, init, &pairs, route)
        .map_err(|e| format!("receipt write failed: {e}"))?;
    if options.target != Target::Cpu
        && !pairs.iter().all(|p| p.gpu.is_some_and(|g| g.backend == Backend::GpuVerified))
    {
        return Err(format!("hardware verification incomplete for count={count}"));
    }
    Ok(())
}

fn terminate(child: &mut Child) -> Result<(), String> {
    match child.kill() {
        Ok(()) => child.wait().map(|_| ()).map_err(|e| format!("worker reap failed: {e}")),
        Err(error) => match child.try_wait() {
            Ok(Some(_)) => Ok(()),
            _ => Err(format!("worker termination failed: {error}")),
        },
    }
}

fn supervise(child: &mut Child, limit: Duration) -> Result<ExitStatus, String> {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {}
            Err(error) => {
                terminate(child)?;
                return Err(format!("worker status failed: {error}"));
            }
        }
        if start.elapsed() >= limit {
            terminate(child)?;
            return Err("worker timeout; host child terminated and reaped".into());
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn run_parent(options: &Options) -> Result<(), String> {
    println!("{HEADER}");
    io::stdout().flush().map_err(|e| e.to_string())?;
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    for count in COUNTS {
        validate_count(count)?;
        let mut command = Command::new(&executable);
        command.args(["--child", options.target.flag(), &count.to_string()]);
        if let Some(source) = &options.user_source {
            command.args(["--allow-user-preset", "--preset", source]);
        }
        let mut child = command.spawn().map_err(|e| format!("worker spawn failed: {e}"))?;
        let status = supervise(&mut child, WORKER_LIMIT)
            .map_err(|e| format!("count={count}: {e}"))?;
        if !status.success() {
            return Err(format!("count={count}: worker exited with {status}"));
        }
    }
    eprintln!("receipt complete: {} fixtures; mode={}", COUNTS.len(), options.target.flag());
    Ok(())
}

fn main() -> Result<(), String> {
    let args = std::env::args_os()
        .skip(1)
        .map(|arg| arg.into_string().map_err(|_| "arguments must be UTF-8".to_owned()))
        .collect::<Result<Vec<_>, _>>()?;
    if args.first().is_some_and(|arg| arg == "--child") {
        if args.len() < 3 {
            return Err("invalid internal worker invocation".into());
        }
        let count = args[2].parse::<usize>().map_err(|_| "invalid worker count")?;
        let mut worker_args = vec![args[1].clone()];
        worker_args.extend_from_slice(&args[3..]);
        run_worker(&Options::parse(&worker_args)?, count)
    } else {
        run_parent(&Options::parse(&args)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;

    fn fake(backend: Backend, millis: u64) -> Sample {
        Sample {
            backend,
            wall: Duration::from_millis(millis),
            reference: Duration::ZERO,
            dispatch: None,
            validation: None,
            error: 0.0,
            bytes: 0,
        }
    }

    #[test]
    fn fixed_fixtures_fit_shared_memory_budget() {
        for count in COUNTS {
            assert!(validate_count(count).is_ok());
        }
        for count in [0, 2, usize::MAX, nodes_gpu_compute::MAX_COUNT + 1] {
            assert!(validate_count(count).is_err());
        }
    }

    #[test]
    fn explicit_approval_and_cpu_default() {
        assert_eq!(Options::parse(&[]).unwrap().target, Target::Cpu);
        let denied = ["--cpu", "--preset", "1,0,0,0,0,1,0,0,0,0,1,0"].map(str::to_owned);
        assert!(Options::parse(&denied).is_err());
        let allowed = ["--cpu", "--allow-user-preset", "--preset", "1,0,0,0,0,1,0,0,0,0,1,0"].map(str::to_owned);
        assert!(Options::parse(&allowed).is_ok());
    }

    #[test]
    fn measured_route_uses_end_to_end_warm_pairs_only() {
        let pair = Pair { cpu: fake(Backend::Cpu, 100), gpu: Some(fake(Backend::GpuVerified, 80)) };
        let mut pairs = [pair; WARM_SAMPLES];
        assert_eq!(measured_route(Target::Vulkan, 65, true, &pairs), Route::GpuMeasured);
        assert_eq!(measured_route(Target::Vulkan, 65, true, &pairs[..4]), Route::CpuUnmeasured);
        assert_eq!(measured_route(Target::Cpu, 65, true, &pairs), Route::CpuForced);
        pairs[0].gpu = Some(fake(Backend::CpuFallback(nodes_gpu_compute::Failure::Timeout), 1));
        assert_eq!(measured_route(Target::Vulkan, 65, true, &pairs), Route::CpuUnmeasured);
        assert_eq!(measured_route(Target::Vulkan, 65, false, &pairs), Route::CpuUnavailable);
    }

    #[test]
    fn cpu_reference_and_cancellation_require_no_device() {
        let (a, b) = fixture(65);
        let cancel = AtomicBool::new(false);
        let result = sample(Preset::default(), &a, &b, None, &cancel).unwrap();
        assert_eq!(result.backend, Backend::Cpu);
        assert_eq!(result.error, 0.0);
        assert_eq!(result.bytes, 0);
        cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(sample(Preset::default(), &a, &b, None, &cancel).is_err());
    }

    #[test]
    fn cooperative_deadline_cancels_work() {
        let result = with_deadline(Duration::from_millis(10), |cancel| {
            let start = Instant::now();
            while !cancel.load(Ordering::Relaxed) && start.elapsed() < Duration::from_secs(2) {
                thread::sleep(Duration::from_millis(1));
            }
            assert!(cancel.load(Ordering::Relaxed));
            Ok(())
        });
        assert_eq!(result.unwrap_err(), "cooperative worker deadline exceeded");
        assert_eq!(with_deadline(Duration::from_secs(1), |_| Ok(42)).unwrap(), 42);
    }

    #[test]
    fn csv_escapes_delimiters_and_line_breaks() {
        assert_eq!(csv_field("a,b\"c\r\nd"), "\"a,b\"\"c\\r\\nd\"");
    }

    #[test]
    fn watchdog_sleeper() {
        if std::env::var_os("NODES_RECEIPT_WATCHDOG_TEST").is_some() {
            thread::sleep(Duration::from_secs(30));
        }
    }

    #[test]
    fn watchdog_terminates_and_reaps_child() {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::watchdog_sleeper"])
            .env("NODES_RECEIPT_WATCHDOG_TEST", "1")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let result = supervise(&mut child, Duration::from_millis(100));
        assert!(result.unwrap_err().starts_with("worker timeout"));
        assert!(child.try_wait().unwrap().is_some());
    }
}
