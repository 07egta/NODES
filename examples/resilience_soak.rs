//! Headless, deterministic NODES resilience soak runner.
//!
//! Run through scripts/run_resilience_soak.py so OS process metrics are sampled
//! independently of this process. UI display toggles and real device-driver
//! removal require a separate interactive hardware session.

use nodes::{
    compute::{
        AcceleratorFailure, Backend, ComputeMode, Vector, VectorAccelerator, add_vectors,
    },
    compute_wgpu::WgpuVectorAccelerator,
    engine::Evaluator,
    latest_channel,
    persistence::{self, History, RecoverySlot},
    templates,
};
use serde_json::{Value, json};
use std::{
    env,
    fs,
    io::{self, Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    path::PathBuf,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};

struct LostDevice;

impl VectorAccelerator for LostDevice {
    fn add(
        &mut self,
        _lhs: &[Vector],
        _rhs: &[Vector],
        _cancel: &AtomicBool,
    ) -> Result<Vec<Vector>, AcceleratorFailure> {
        Err(AcceleratorFailure::DeviceLost)
    }
}

fn env_u64(name: &str, default: u64) -> Result<u64, String> {
    env::var(name)
        .ok()
        .map(|value| {
            value
                .parse::<u64>()
                .map_err(|error| format!("{name} is not an unsigned integer: {error}"))
        })
        .transpose()
        .map(|value| value.unwrap_or(default))
}

fn env_bool(name: &str) -> bool {
    matches!(
        env::var(name).as_deref(),
        Ok("1") | Ok("true") | Ok("TRUE") | Ok("yes")
    )
}

fn emit(value: Value) -> Result<(), String> {
    println!("{value}");
    io::stdout()
        .flush()
        .map_err(|error| format!("flush telemetry: {error}"))
}

fn quantile(samples: &[f64], fraction: f64) -> Option<f64> {
    if samples.is_empty() {
        return None;
    }
    let mut ordered = samples.to_vec();
    ordered.sort_by(f64::total_cmp);
    let index = ((ordered.len() - 1) as f64 * fraction).round() as usize;
    ordered.get(index).copied()
}

fn worker_panic_probe() -> Result<(), String> {
    let (sender, receiver) = latest_channel::channel::<u64>();
    let worker = thread::spawn(move || {
        sender.send(1393).expect("publish final test result");
        panic!("injected worker panic for resilience soak");
    });
    if worker.join().is_ok() {
        return Err("worker panic injection did not panic".into());
    }
    if receiver.recv().map_err(|error| error.to_string())? != 1393 {
        return Err("worker panic changed the final pending result".into());
    }
    if receiver.recv().is_ok() {
        return Err("worker panic did not close the result channel".into());
    }
    Ok(())
}

fn ipc_disconnect_probe() -> Result<(), String> {
    // Loopback only: this checks stream EOF, not a production GUI IPC protocol.
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .map_err(|error| format!("bind loopback IPC probe: {error}"))?;
    let address = listener
        .local_addr()
        .map_err(|error| format!("read loopback address: {error}"))?;
    let server = thread::spawn(move || -> io::Result<Vec<u8>> {
        let (mut stream, _) = listener.accept()?;
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes)?;
        Ok(bytes)
    });
    let mut client = TcpStream::connect(address)
        .map_err(|error| format!("connect loopback IPC probe: {error}"))?;
    client
        .write_all(b"NODES-SOAK-IPC-PROBE\n")
        .map_err(|error| format!("write IPC probe: {error}"))?;
    client
        .shutdown(Shutdown::Write)
        .map_err(|error| format!("disconnect IPC probe: {error}"))?;
    let received = server
        .join()
        .map_err(|_| "IPC server thread panicked".to_string())?
        .map_err(|error| format!("read IPC stream: {error}"))?;
    if received != b"NODES-SOAK-IPC-PROBE\n" {
        return Err("IPC probe payload changed across disconnect".into());
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let target_seconds = env_u64("NODES_SOAK_DURATION_SECS", 86_400)?;
    let pressure_bytes = env_u64("NODES_SOAK_PRESSURE_BYTES", 16 * 1024 * 1024)? as usize;
    let idle_ms = env_u64("NODES_SOAK_IDLE_MS", 250)?;
    let mut seed = env_u64("NODES_SOAK_SEED", 1393)?;
    let use_gpu = env_bool("NODES_SOAK_GPU");

    if target_seconds == 0 {
        return Err("NODES_SOAK_DURATION_SECS must be greater than zero".into());
    }
    if pressure_bytes > 64 * 1024 * 1024 {
        return Err("pressure allocation is capped at 64 MiB".into());
    }
    if idle_ms > 5_000 {
        return Err("idle interval is capped at 5000 ms".into());
    }

    let workdir = env::var_os("NODES_SOAK_WORKDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            env::temp_dir().join(format!("nodes-resilience-soak-{}", std::process::id()))
        });
    fs::create_dir_all(&workdir).map_err(|error| format!("create soak workspace: {error}"))?;
    let project_path = workdir.join("active.morph");

    let mut project = templates::create(0);
    let mut history = History::default();
    let mut evaluator = Evaluator::default();
    evaluator.set_max_threads(1);
    let mut gpu = use_gpu.then(WgpuVectorAccelerator::default);
    let mut gpu_verified = 0_u64;
    let mut gpu_fallback = 0_u64;
    let mut fault_injections = 0_u64;
    let mut recovery_successes = 0_u64;
    let mut worker_panic_injections = 0_u64;
    let mut ipc_disconnect_injections = 0_u64;
    let mut gpu_device_loss_injections = 0_u64;
    let mut evaluation_cancel_injections = 0_u64;
    let mut iterations = 0_u64;
    let mut latency_window = Vec::with_capacity(512);
    let started = Instant::now();
    let mut last_report = Instant::now();

    // These probes use a local channel and loopback only. The current main
    // branch has no production GUI IPC transport to exercise.
    worker_panic_probe()?;
    worker_panic_injections += 1;
    fault_injections += 1;
    recovery_successes += 1;
    ipc_disconnect_probe()?;
    ipc_disconnect_injections += 1;
    fault_injections += 1;
    recovery_successes += 1;

    let cancel = AtomicBool::new(false);
    let lhs = [[1.0_f32, 2.0, 3.0]];
    let rhs = [[4.0_f32, 5.0, 6.0]];

    while started.elapsed() < Duration::from_secs(target_seconds) {
        let cycle_started = Instant::now();
        let before = project.clone();
        history.checkpoint(&project);

        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let jitter = (seed % 1000) as f64 / 1_000_000.0;
        let first = project
            .graph
            .nodes
            .first_mut()
            .ok_or_else(|| "template has no nodes".to_string())?;
        let radius = first
            .params
            .get("radius")
            .copied()
            .ok_or_else(|| "template's first node has no radius parameter".to_string())?;
        first.params.insert(
            "radius".into(),
            (radius + jitter - 0.0005).clamp(0.1, 1000.0),
        );
        let edited = project.clone();

        if !history.undo(&mut project) || project != before {
            return Err("undo did not restore the pre-edit project".into());
        }
        if !history.redo(&mut project) || project != edited {
            return Err("redo did not restore the edited project".into());
        }

        let evaluation = evaluator.evaluate(&project.graph, &|| false);
        if evaluation.cancelled || evaluation.outputs.is_empty() {
            return Err("normal evaluation failed during soak".into());
        }

        if iterations % 17 == 0 {
            let polls = AtomicUsize::new(0);
            let interrupted = evaluator.evaluate(&project.graph, &|| {
                polls.fetch_add(1, Ordering::Relaxed) >= 2
            });
            evaluation_cancel_injections += 1;
            fault_injections += 1;
            if !interrupted.cancelled {
                return Err("evaluation cancellation injection was not observed".into());
            }
            let retried = evaluator.evaluate(&project.graph, &|| false);
            if retried.cancelled || retried.outputs.is_empty() {
                return Err("evaluation did not recover after cancellation".into());
            }
            recovery_successes += 1;
        }

        persistence::save_with_backup(&project_path, &project)
            .map_err(|error| format!("save cycle {iterations}: {error}"))?;
        let reopened = persistence::load(&project_path)
            .map_err(|error| format!("reload cycle {iterations}: {error}"))?;
        if reopened != project {
            return Err(format!("save/reload mismatch at cycle {iterations}"));
        }
        drop(reopened);

        let slot = RecoverySlot::new(&project_path)?;
        slot.save(&project)?;
        let restored = persistence::load(slot.path())
            .map_err(|error| format!("recovery slot reload: {error}"))?;
        if restored != project {
            return Err(format!("recovery slot mismatch at cycle {iterations}"));
        }
        slot.clear()?;

        let mut lost = LostDevice;
        let fallback = add_vectors(
            &lhs,
            &rhs,
            ComputeMode::PreferAccelerator,
            Some(&mut lost),
            &cancel,
        )
        .map_err(|error| format!("CPU fallback after device loss: {error:?}"))?;
        gpu_device_loss_injections += 1;
        fault_injections += 1;
        if fallback.backend != Backend::CpuFallback(AcceleratorFailure::DeviceLost)
            || fallback.values != vec![[5.0, 7.0, 9.0]]
        {
            return Err("device-loss injection did not publish the CPU reference".into());
        }
        recovery_successes += 1;

        if let Some(accelerator) = gpu.as_mut() {
            let result = add_vectors(
                &lhs,
                &rhs,
                ComputeMode::PreferAccelerator,
                Some(accelerator),
                &cancel,
            )
            .map_err(|error| format!("optional WGPU soak dispatch: {error:?}"))?;
            match result.backend {
                Backend::AcceleratorVerified => gpu_verified += 1,
                _ => gpu_fallback += 1,
            }
            if result.values != vec![[5.0, 7.0, 9.0]] {
                return Err("optional WGPU dispatch changed the CPU reference".into());
            }
        }

        let mut pressure = Vec::new();
        pressure
            .try_reserve_exact(pressure_bytes)
            .map_err(|error| format!("bounded memory pressure allocation: {error}"))?;
        pressure.resize(pressure_bytes, (iterations & 0xff) as u8);
        let checksum = pressure
            .iter()
            .step_by(4096)
            .fold(0_u64, |sum, byte| sum.wrapping_add(u64::from(*byte)));
        std::hint::black_box(checksum);
        drop(pressure);

        iterations += 1;
        let cycle_ms = cycle_started.elapsed().as_secs_f64() * 1000.0;
        if latency_window.len() == 512 {
            latency_window.remove(0);
        }
        latency_window.push(cycle_ms);

        if last_report.elapsed() >= Duration::from_secs(60) {
            emit(json!({
                "event": "sample",
                "elapsed_seconds": started.elapsed().as_secs_f64(),
                "iterations": iterations,
                "cycle_p50_ms": quantile(&latency_window, 0.50),
                "cycle_p95_ms": quantile(&latency_window, 0.95),
                "fault_injections": fault_injections,
                "recovery_successes": recovery_successes,
                "gpu_verified": gpu_verified,
                "gpu_fallback": gpu_fallback,
                "memory_pressure_bytes": pressure_bytes,
            }))?;
            last_report = Instant::now();
        }

        if idle_ms > 0 {
            thread::sleep(Duration::from_millis(idle_ms));
        }
    }

    let elapsed = started.elapsed().as_secs_f64();
    let rate = if fault_injections == 0 {
        None
    } else {
        Some(recovery_successes as f64 / fault_injections as f64)
    };
    let adapter_name = gpu
        .as_ref()
        .and_then(|accelerator| accelerator.adapter_info())
        .map(|info| info.name.clone());

    emit(json!({
        "event": "summary",
        "target_seconds": target_seconds,
        "actual_continuous_seconds": elapsed,
        "iterations": iterations,
        "fault_injections": fault_injections,
        "recovery_successes": recovery_successes,
        "recovery_success_rate": rate,
        "fault_breakdown": {
            "worker_panic": worker_panic_injections,
            "ipc_disconnect": ipc_disconnect_injections,
            "gpu_device_loss": gpu_device_loss_injections,
            "evaluation_cancel": evaluation_cancel_injections,
        },
        "save_reload_cycles": iterations,
        "undo_redo_cycles": iterations,
        "recovery_slot_cycles": iterations,
        "gpu_requested": use_gpu,
        "gpu_adapter": adapter_name,
        "gpu_verified": gpu_verified,
        "gpu_fallback": gpu_fallback,
        "memory_pressure_bytes": pressure_bytes,
        "cycle_p50_ms": quantile(&latency_window, 0.50),
        "cycle_p95_ms": quantile(&latency_window, 0.95),
        "ui_display_toggle": "not_exercised_headless",
        "vram_bytes": Value::Null,
        "workspace": workdir,
    }))?;
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("resilience soak failed: {error}");
        std::process::exit(1);
    }
}
