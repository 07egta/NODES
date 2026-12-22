//! Independent, bounded fault-injection tests for the resilience boundary.
//!
//! These tests use only temporary files, loopback sockets and bounded allocations.
//! They never fill a real disk, exhaust system memory, or touch a user's project.

use nodes::{
    compute::{AcceleratorFailure, Backend, ComputeMode, Vector, VectorAccelerator, add_vectors},
    engine::Evaluator,
    latest_channel, persistence, templates,
};
use std::{
    fs,
    io::{Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = format!(
            "{stamp}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(format!(
            "nodes-resilience-faults-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir(&path).expect("create isolated scratch directory");
        Self(path)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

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

#[test]
fn injected_gpu_device_loss_publishes_only_the_cpu_reference() {
    let lhs = [[1.0, -0.0, 3.0]];
    let rhs = [[4.0, 0.0, 6.0]];
    let mut lost = LostDevice;
    let cancel = AtomicBool::new(false);

    let result = add_vectors(
        &lhs,
        &rhs,
        ComputeMode::PreferAccelerator,
        Some(&mut lost),
        &cancel,
    )
    .expect("CPU reference remains available after device loss");

    assert_eq!(
        result.backend,
        Backend::CpuFallback(AcceleratorFailure::DeviceLost)
    );
    assert_eq!(result.values, vec![[5.0, 0.0, 9.0]]);
}

#[test]
fn panicking_worker_closes_the_result_channel_and_releases_its_pending_payload() {
    let (sender, receiver) = latest_channel::channel::<Arc<Vec<u8>>>();
    let payload = Arc::new(vec![0x5a; 1024 * 1024]);
    let weak = Arc::downgrade(&payload);

    let worker = thread::spawn(move || {
        sender
            .send(payload)
            .expect("publish final complete snapshot");
        panic!("injected worker panic");
    });

    assert!(
        worker.join().is_err(),
        "the worker panic must be observable"
    );
    let delivered = receiver
        .recv()
        .expect("a completed pending snapshot remains readable");
    assert_eq!(delivered.len(), 1024 * 1024);
    drop(delivered);

    assert!(
        receiver.recv().is_err(),
        "dropping the panicked worker's sender must close the channel"
    );
    assert!(
        weak.upgrade().is_none(),
        "the completed snapshot must be released after consumption"
    );
}

#[test]
fn loopback_ipc_disconnect_is_observed_as_eof_without_replaying_the_request() {
    // Main does not currently contain the GUI IPC transport. This exercises the
    // operating-system stream disconnect contract without claiming protocol coverage.
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback only");
    let address = listener.local_addr().unwrap();

    let server = thread::spawn(move || -> std::io::Result<Vec<u8>> {
        let (mut stream, _) = listener.accept()?;
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes)?;
        Ok(bytes)
    });

    let mut client = TcpStream::connect(address).expect("connect to loopback test peer");
    client
        .write_all(b"NODES-FAULT-INJECTION-REQUEST\n")
        .expect("write one request");
    client
        .shutdown(Shutdown::Write)
        .expect("inject orderly peer disconnect");

    let received = server
        .join()
        .expect("server thread completes")
        .expect("server observes EOF");
    assert_eq!(received, b"NODES-FAULT-INJECTION-REQUEST\n");
}

#[test]
fn read_only_save_failure_preserves_the_last_good_project_byte_for_byte() {
    let scratch = Scratch::new();
    let path = scratch.file("read-only.morph");
    let original = templates::create(0);
    persistence::save(&path, &original).expect("write initial project");
    let before = fs::read(&path).expect("read original bytes");

    let mut read_only = fs::metadata(&path).unwrap().permissions();
    read_only.set_readonly(true);
    fs::set_permissions(&path, read_only).expect("set read-only attribute");

    let mut replacement = original.clone();
    replacement.name.push_str("-replacement");
    assert!(
        persistence::save(&path, &replacement).is_err(),
        "read-only target must reject replacement"
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(persistence::load(&path).unwrap(), original);

    // Windows refuses to remove a read-only file during scratch cleanup.
    let mut writable = fs::metadata(&path).unwrap().permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        writable.set_mode(writable.mode() | 0o200);
    }
    #[cfg(not(unix))]
    writable.set_readonly(false);
    fs::set_permissions(&path, writable).expect("restore scratch file permissions");
}

#[test]
fn bounded_memory_pressure_and_capacity_overflow_leave_existing_state_unchanged() {
    let mut sentinel = vec![0x3c_u8; 4096];
    let before = sentinel.clone();

    // This is a deterministic allocator-capacity failure, not an OS-wide OOM.
    assert!(sentinel.try_reserve_exact(usize::MAX).is_err());
    assert_eq!(sentinel, before);

    // A small, explicit pressure block proves allocation/release without risking
    // the runner or developer machine.
    let mut pressure = Vec::new();
    pressure
        .try_reserve_exact(8 * 1024 * 1024)
        .expect("bounded 8 MiB pressure allocation");
    pressure.resize(8 * 1024 * 1024, 0xa5);
    assert_eq!(pressure[0], 0xa5);
    assert_eq!(pressure[pressure.len() - 1], 0xa5);
    drop(pressure);
    assert_eq!(sentinel, before);
}

#[test]
fn cancelled_evaluation_can_be_retried_without_a_stale_partial_result() {
    let project = templates::create(0);
    let mut evaluator = Evaluator::default();
    evaluator.set_max_threads(1);
    let polls = AtomicUsize::new(0);

    let interrupted = evaluator.evaluate(&project.graph, &|| {
        polls.fetch_add(1, Ordering::Relaxed) >= 2
    });
    assert!(
        interrupted.cancelled,
        "the injected cancellation must be observed"
    );

    let recovered = evaluator.evaluate(&project.graph, &|| false);
    assert!(!recovered.cancelled);
    assert!(!recovered.outputs.is_empty());
    assert_eq!(recovered.outputs.len(), project.graph.nodes.len());
}
