//! Independent execution-selection contract; no hardware required.
use nodes::compute::{
    AcceleratorFailure, Backend, ComputeMode, Vector, VectorAccelerator, add_vectors,
};
use nodes::compute_policy::{Mode, Precision, Profile, Resources, Route, Workload, choose};
use std::hint::black_box;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

const SHARED_BUDGET: u64 = 8 * 1024 * 1024;
const FULL_BUDGET: u64 = 16 * 1024 * 1024;

fn work(elements: usize) -> Workload {
    let bytes = elements as u64 * 16;
    Workload {
        kernel_revision: 1,
        adapter_generation: 1,
        elements,
        upload_bytes: bytes * 2,
        download_bytes: bytes,
        cold: false,
    }
}

fn resources(workload: Workload, budget_bytes: u64) -> Resources {
    let binding = workload.elements as u64 * 16;
    Resources {
        available: true,
        required_bytes: binding * 4,
        budget_bytes,
        largest_binding_bytes: binding,
        max_binding_bytes: 4 * 1024 * 1024,
    }
}

fn receipt(workload: Workload, cpu_us: u64, gpu_us: u64) -> Profile {
    Profile {
        workload,
        samples: 5,
        cpu_wall: Duration::from_micros(cpu_us),
        gpu_wall: Duration::from_micros(gpu_us),
    }
}

fn auto(workload: Workload, res: Resources, profile: Option<Profile>) -> Route {
    choose(
        Mode::Auto,
        Precision::ApproximateValidated,
        workload,
        res,
        profile,
    )
}

#[test]
fn workload_break_even_matrix() {
    // Synthetic transfer-inclusive receipts, NOT measured hardware times.
    for (elements, cpu_us, gpu_us, expected) in [
        (1, 10, 150, Route::CpuNotFaster),
        (64, 15, 160, Route::CpuNotFaster),
        (4096, 350, 281, Route::CpuNotFaster),
        (4096, 350, 280, Route::GpuMeasured),
        (65_536, 4_000, 1_800, Route::GpuMeasured),
        (262_144, 20_000, 6_000, Route::CpuResourceLimit),
    ] {
        let workload = work(elements);
        let res = resources(workload, SHARED_BUDGET);
        assert_eq!(
            auto(workload, res, Some(receipt(workload, cpu_us, gpu_us))),
            expected,
            "elements={elements}, cpu={cpu_us}, gpu={gpu_us}"
        );
    }

    let workload = work(262_144);
    let res = resources(workload, FULL_BUDGET);
    assert_eq!(res.required_bytes, FULL_BUDGET);
    assert_eq!(workload.upload_bytes, 8 * 1024 * 1024);
    assert_eq!(workload.download_bytes, 4 * 1024 * 1024);
    let measured = Some(receipt(workload, 20_000, 6_000));
    assert_eq!(auto(workload, res, measured), Route::GpuMeasured);
    let constrained = Resources {
        budget_bytes: res.budget_bytes - 1,
        ..res
    };
    assert_eq!(
        auto(workload, constrained, measured),
        Route::CpuResourceLimit
    );
}

#[test]
fn transfer_and_cold_profiles_do_not_alias() {
    let resident = Workload {
        upload_bytes: 0,
        download_bytes: 0,
        ..work(4096)
    };
    let transferred = work(4096);
    let cold = Workload {
        cold: true,
        ..transferred
    };
    let res = resources(transferred, SHARED_BUDGET);
    let fast = receipt(resident, 350, 200);
    assert_eq!(auto(resident, res, Some(fast)), Route::GpuMeasured);
    assert_eq!(auto(transferred, res, Some(fast)), Route::CpuUnmeasured);
    let transfer_receipt = receipt(transferred, 350, 450);
    assert_eq!(
        auto(transferred, res, Some(transfer_receipt)),
        Route::CpuNotFaster
    );
    let warm = receipt(transferred, 350, 250);
    assert_eq!(auto(cold, res, Some(warm)), Route::CpuUnmeasured);
    assert_eq!(
        auto(cold, res, Some(receipt(cold, 350, 4000))),
        Route::CpuNotFaster
    );
}

#[test]
fn stale_or_incomplete_receipts_cannot_enable_gpu() {
    let workload = work(4096);
    let res = resources(workload, SHARED_BUDGET);
    let valid = receipt(workload, 350, 200);
    for changed in [
        Workload {
            kernel_revision: 2,
            ..workload
        },
        Workload {
            adapter_generation: 2,
            ..workload
        },
        Workload {
            elements: workload.elements + 1,
            ..workload
        },
        Workload {
            upload_bytes: workload.upload_bytes + 16,
            ..workload
        },
        Workload {
            download_bytes: workload.download_bytes + 16,
            ..workload
        },
    ] {
        assert_eq!(auto(changed, res, Some(valid)), Route::CpuUnmeasured);
    }
    for invalid in [
        Profile {
            samples: 4,
            ..valid
        },
        Profile {
            cpu_wall: Duration::ZERO,
            ..valid
        },
        Profile {
            gpu_wall: Duration::ZERO,
            ..valid
        },
    ] {
        assert_eq!(auto(workload, res, Some(invalid)), Route::CpuUnmeasured);
    }
    assert_eq!(auto(workload, res, None), Route::CpuUnmeasured);
}

#[test]
fn safety_gates_precede_measured_and_preferred_gpu() {
    let workload = work(65_536);
    let res = resources(workload, SHARED_BUDGET);
    let measured = Some(receipt(workload, 4000, 1000));
    for mode in [Mode::Auto, Mode::PreferGpu] {
        let select = |w, r| choose(mode, Precision::ApproximateValidated, w, r, measured);
        assert_eq!(
            choose(mode, Precision::ExactCad, workload, res, measured),
            Route::CpuPrecision
        );
        assert_eq!(select(work(0), res), Route::CpuEmpty);
        assert_eq!(
            select(
                workload,
                Resources {
                    available: false,
                    ..res
                }
            ),
            Route::CpuUnavailable
        );
        for limited in [
            Resources {
                budget_bytes: res.required_bytes - 1,
                ..res
            },
            Resources {
                max_binding_bytes: res.largest_binding_bytes - 1,
                ..res
            },
            Resources {
                required_bytes: 0,
                ..res
            },
            Resources {
                required_bytes: res.largest_binding_bytes - 1,
                ..res
            },
            Resources {
                required_bytes: u64::MAX,
                ..res
            },
        ] {
            assert_eq!(select(workload, limited), Route::CpuResourceLimit);
        }
    }
    assert_eq!(
        choose(
            Mode::Cpu,
            Precision::ApproximateValidated,
            workload,
            res,
            measured
        ),
        Route::CpuForced
    );
}

struct FailingAdapter {
    calls: usize,
    failure: AcceleratorFailure,
}

impl VectorAccelerator for FailingAdapter {
    fn add(
        &mut self,
        _: &[Vector],
        _: &[Vector],
        _: &AtomicBool,
    ) -> Result<Vec<Vector>, AcceleratorFailure> {
        self.calls += 1;
        Err(self.failure)
    }
}

// Test-side bridge models the required scheduler boundary; it is not a
// production graph scheduler and does not modify the vector kernel.
fn compute_mode(route: Route) -> ComputeMode {
    match route {
        Route::GpuMeasured | Route::GpuPreferred => ComputeMode::PreferAccelerator,
        _ => ComputeMode::CpuOnly,
    }
}

#[test]
fn selected_cpu_never_dispatches_and_gpu_failure_preserves_reference() {
    let lhs = [[1.0, -0.0, 3.0]];
    let rhs = [[2.0, -0.0, -1.0]];
    let cancel = AtomicBool::new(false);
    let workload = work(lhs.len());
    let res = resources(workload, SHARED_BUDGET);
    let reference = add_vectors(&lhs, &rhs, ComputeMode::CpuOnly, None, &cancel).unwrap();
    let cpu = auto(workload, res, None);
    assert_eq!(cpu, Route::CpuUnmeasured);
    let gpu = choose(
        Mode::PreferGpu,
        Precision::ApproximateValidated,
        workload,
        res,
        None,
    );
    assert_eq!(gpu, Route::GpuPreferred);

    for failure in [
        AcceleratorFailure::Unavailable,
        AcceleratorFailure::DeviceLost,
        AcceleratorFailure::ResourceLimit,
        AcceleratorFailure::Dispatch,
        AcceleratorFailure::Readback,
        AcceleratorFailure::InvalidOutput,
    ] {
        let mut adapter = FailingAdapter { calls: 0, failure };
        let forced = add_vectors(&lhs, &rhs, compute_mode(cpu), Some(&mut adapter), &cancel)
            .unwrap();
        assert_eq!(adapter.calls, 0);
        assert_eq!(forced.backend, Backend::CpuForced);
        let fallback = add_vectors(&lhs, &rhs, compute_mode(gpu), Some(&mut adapter), &cancel)
            .unwrap();
        assert_eq!(adapter.calls, 1);
        assert_eq!(fallback.backend, Backend::CpuFallback(failure));
        assert_eq!(
            fallback.values[0].map(f32::to_bits),
            reference.values[0].map(f32::to_bits)
        );
    }
}

#[test]
#[ignore = "informational CPU-only routing overhead receipt, no GPU"]
fn cpu_routing_overhead_receipt() {
    println!("elements,sample,decisions,elapsed_ns,ns_per_decision");
    const ITERATIONS: u32 = 100_000;
    for elements in [1, 64, 4096, 65_536, 262_144] {
        let workload = work(elements);
        let res = Resources {
            available: false,
            ..resources(workload, SHARED_BUDGET)
        };
        for sample in 0..5 {
            let start = Instant::now();
            for _ in 0..ITERATIONS {
                black_box(auto(black_box(workload), black_box(res), None));
            }
            let elapsed = start.elapsed().as_nanos();
            println!(
                "{elements},{sample},{ITERATIONS},{elapsed},{}",
                elapsed / u128::from(ITERATIONS)
            );
        }
        assert_eq!(auto(workload, res, None), Route::CpuUnavailable);
    }
}
