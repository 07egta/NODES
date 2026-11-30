# KERNEL EVOLUTION Ω08 — CPU and GPU NURBS evaluation

2026-11-29 JST. Branch feat/kernel-evolution-08-gpu-nurbs. Draft, partial implementation.

## Baseline and ownership

Main has eframe/glow, f64 curve/surface and SolidCraft bridge; compute.rs and compute_policy.rs provide CPU reference and routing contracts, not a hardware adapter. Cargo.lock already lists wgpu 27.0.1 transitively. Do not replace the existing device/worker or serialized IDs. PR #238 covers compute correctness, #220 adaptive surface tessellation, #257 performance comparison. Leave those changes separate.

References inspected:
- https://github.com/virtualritz/monstertruck/blob/master/Cargo.toml (blob ef991fc1fe2b7a234f18aa9fddda43d2c858661d): wgpu 29; incompatible API should not be copied blindly.
- https://github.com/virtualritz/monstertruck/blob/master/monstertruck-gpu/src/lib.rs (blob d1c89406d8874e63b76cc667e69dd5ea04967452) and buffer_handler.rs (blob 289ea969b45715e9e18b1704ba40733901b65b9f): separate device/queue, shared buffer ownership, stride and size checks. Apache-2.0; design reference only, no upstream implementation copied.
- https://github.com/tangency-labs/solidcore and https://github.com/NVIDIA-Omniverse/usd-brep README: exact geometry, topology and validation separate from tessellation. No foreign kernel code imported.
- wgpu v27.0.1 device API, compute pipeline descriptor and PollType reviewed against upstream source.

## Implementation

1. CPU: replace temporary heap vectors in f64 NURBS surface basis/derivative recurrences with bounded arrays (41 elements per buffer), retain arithmetic order and support windows, bound iso-curve iteration to real controls. The old recurrences are retained in test-only reference code; compare all degrees, both smallest and max control counts, repeated interior knots, endpoints and 129 grid parameters. No f32 approximation on exact CPU path. No allocation-free claim about the full surface evaluator.
2. Standalone tools/gpu-nurbs-lab: independently implemented WGSL de Boor curve position sampling; four storage buffers plus a uniform, 16-byte homogeneous control/output stride, local origin, 64-thread dispatch, repeated-knot handling and explicit bounds. Uses separate opt-in Cargo workspace with exact direct dependency versions; transitive lockfile not generated here. Main application dependencies, startup and persistence unchanged.
3. Experiment: 4,096 / 65,536 / 262,144 samples; rational cubic with repeated interior knot, translated coordinates, explicit endpoint/knot samples. Compare every output with existing NODES f64 curve evaluator using same representable parameter. Reject invalid or >0.001 mm deviation. Reuse allocated buffers within each size, alternate seven CPU/GPU timed pairs after warmup, include parameter upload, dispatch, copy, map, host decoding; report separate initialization and allocation costs, max/RMS error and logical GPU buffer byte count (not actual VRAM/RSS). The standalone lab does not automatically select a backend for the application. No device initialization timeout guarantee; run isolated from desktop and stop if stalled. No zero-copy claim.

## Actual checks

Python NumPy simulation of f32 recurrence compared with independent SciPy f64 BSpline:
| Samples | Max mm | RMS mm |
|---:|---:|---:|
| 4096 | 1.09828938e-5 | 2.44558523e-6 |
| 65536 | 1.31564343e-5 | 2.44989287e-6 |
| 262144 | 1.47959752e-5 | 2.42782489e-6 |

All 331,776 simulated points passed 0.001 mm threshold. Reproduce: python tools/gpu-nurbs-lab/check_recurrence.py (NumPy/SciPy). This does not validate Rust, WGSL compilation, GPU drivers, speed or hardware memory usage. Local cargo/rustc unavailable; git clone DNS failed.

## Next validation

- Root: cargo fmt --all --check; cargo clippy --workspace --all-targets --locked -- -D warnings; cargo test --locked --all-targets. Inspect parity tests and benchmark CPU before/after on same host.
- Opt-in Windows and Linux: cargo run --release --manifest-path tools/gpu-nurbs-lab/Cargo.toml -- --vulkan; on Windows also --dx12. Generate and review standalone lockfile; check licenses. Record adapter/driver, backend, raw timing pairs, actual process RSS/device memory, repeated runs and device-loss behavior. Do not use software adapter timing as hardware evidence. Rust formatting and WGSL validation are still pending.
- Only after native validation integrate a bounded asynchronous preview worker, device-lost recovery, cancellation/generation checks, calibrated CPU/GPU routing and resource budgets. Test Intel Arc integrated GPU without mandatory GPU startup.
- Extend to tensor-product surface evaluation, adaptive tessellation (topology on CPU), mesh normals, BVH/nearest and intersection candidates with conservative false-negative protection. Retain f64 for exact predicates, final geometry, curvature, export and topology. Investigate SIMD, batch cache, staging/pooling, asynchronous dispatch and transfer minimization using measurements. No GPU acceleration for these remaining functions is claimed.
