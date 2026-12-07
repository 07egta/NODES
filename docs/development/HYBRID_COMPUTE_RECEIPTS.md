# Hybrid Compute: bounded presets and hardware receipts

Base: `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd` (2026-12-07).
Refs #163, #164, #171, #172 — partial, not acceptance or issue closure.

## 監査と変更範囲

- #175 / #182 / #349 / #422: existing bounded CPU reference, routing policy, verified desktop wgpu vector path and diagnostics. Main's desktop dependency still uses GLES and is not a GPU-free optional build.
- #885: desktop vector scratch reuse and measured Auto routing; #1099: resident data admission, cache pins and epochs. Both are open at the audit. Neither is reimplemented or assumed merged.
- #1125 / #1147: individual experimental SDF/field/nearest kernels; #982 / #983: other product performance suites. This work does not change their files or the engine, rendering, graph, persistence, SDF, physics, dependencies, or existing shader.
- Existing isolated `tools/gpu-compute` uses wgpu 27, DX12/Vulkan, a low-power adapter preference, one persistent set of four storage/readback buffers plus uniforms, full CPU verification and bounded polling. That is an experiment, not a graph-wide GPU-resident scheduler.

## Safe first increment of #172

The user supplies only 12 comma-separated finite decimal coefficients in [-16,16] for a 3×4 affine transform. At most 256 bytes. Explicit `--allow-user-preset` is required for a user preset, with no automatic project-load execution. The default is CPU-only. Numeric coefficients become the uniforms for the existing fixed affine branch in `batch.wgsl`; user text is never concatenated into WGSL, used as a path, or passed to a shell. No custom bindings, workgroup sizes, loops, resource allocations, IO, or code injection are admitted. The preset lives only in the isolated example, not the GUI, saved projects, or a registered node.

Fixed sizes: 1, 63, 64, 65, 4096, 65536; workgroup size is the existing 64. Maximum 1024 workgroups per dispatch; at most six GPU dispatches per size (one first-use and five warm). One child per size, no concurrent jobs. Logical buffer budget 8 MiB; maximum allocated payload at 65536 elements is 4,194,368 bytes (64 × count + 64). Host reference, driver memory, queue staging and allocation overhead are not measured or included in that number. This is an experimental conservative budget, not a system-wide VRAM cap.

A cooperative 35-second deadline marks the cancellation flag; the outer parent polls the isolated child and attempts termination and reaping at 45 seconds per fixture. Existing adapter/device initialization and some driver calls are not cooperatively interruptible. Killing the host worker does **not** prove cancellation/preemption of GPU commands, driver cleanup or recovery from an OS-level hang. Direct internal worker invocation is not an isolation boundary; use the documented parent commands. If parent itself is killed, orphan cleanup is not guaranteed. Arbitrary WGSL remains deliberately disabled; no untrusted shader is sent to the driver. A future research feature requires separate containment, resource and execution validation before enabling it.

## 再現手順

Use the exact tested source SHA. Save the compiler version, OS and driver version, power mode, whether plugged in, and generated isolated crate Cargo.lock/its hash. The standalone manifest is not part of root workspace; no claim of a dependency-locked build.

```sh
cargo test --manifest-path tools/gpu-compute/Cargo.toml --lib --example hybrid_compute_receipt
cargo run --release --manifest-path tools/gpu-compute/Cargo.toml --example hybrid_compute_receipt -- --cpu > cpu-receipt.csv
cargo run --release --manifest-path tools/gpu-compute/Cargo.toml --example hybrid_compute_receipt -- --dx12 > dx12-receipt.csv
cargo run --release --manifest-path tools/gpu-compute/Cargo.toml --example hybrid_compute_receipt -- --vulkan > vulkan-receipt.csv
cargo run --release --manifest-path tools/gpu-compute/Cargo.toml --example hybrid_compute_receipt -- --cpu --allow-user-preset --preset "1,0,0,3,0,1,0,-2,0,0,1,4" > preset-receipt.csv
```

Run DX12 on Windows Intel Arc first; then Vulkan on the same machine if supported, and separately on AMD/NVIDIA machines. The existing engine requests a low-power adapter; there is no explicit adapter index selector. Check the actual adapter name/vendor/device, backend, driver and device type on **every** row. Integrated/discrete classification is necessary for this example's GPU acceptance, but does not independently prove physical hardware (e.g. virtualization). Verify the machine and driver externally. Apple Metal is unsupported by this manifest; do not label it tested. A GPU request exits nonzero if initialization fails, the adapter classification is rejected, any result falls back, or a worker times out. CPU-only rows remain diagnostic, not GPU acceptance.

The parent emits one CSV header, six rows per completed fixture (36 total on success); stdout may contain partial records on a failed parent run. Require exit status zero, all sizes and phases, and `GpuVerified` for each GPU row. A missing row or nonzero exit invalidates a complete GPU run. No speedup is assumed. The CPU-only CI uses debug builds for smoke checks; do not compare its timings with release runs.

## Receipt definitions

- Cold: first CPU call before initialization, followed by a new GPU engine and its first verified attempt. Warm: five alternating-order CPU-only and GPU attempts with the same engine and same workload. This is first-use within a fresh child, not a cold OS/driver cache.
- `cpu_only_wall_ns`: wall time of the entire CPU-only execute. `cpu_reference_ns`: reference time within the published attempt. `gpu_dispatch_readback_ns`: existing dispatch path, including upload, polling, and readback; not GPU kernel-only time. `validation_ns`: existing validation. `gpu_attempt_end_to_end_ns`: CPU reference + dispatch/readback + verification + other execute overhead, including fallback when status says so. `init_ns`: first engine initialization. `cold_init_plus_attempt_ns`: sum of init and first attempt durations, not a continuous host timeline. The separate scalar audit is outside timed execute.
- `independent_max_abs_error`: separate scalar affine audit against f64 on the same f32 input; absolute 2e-4 + relative 1e-5. A known analytic point is also tested. Full CPU verification stays enabled; no precision relaxation or exact CAD predicates are moved to the GPU.
- Successful upload/download payload estimates (32×count+64 and 16×count) come from the existing buffer writes/copy. No bus, queue or physical memory counter is inferred. Missing timing/payload fields are blank, not zero measurements.
- Auto receipt uses the existing `compute_policy::choose` on median CPU-only and **verified end-to-end** GPU warm wall time with five verified pairs and the 20% margin. A failed or missing GPU is unavailable. The successful storage binding size is used only as a verified lower bound, not as the adapter's actual maximum. The profile is process-local and does not modify routing, cache, graph or project settings.
- Separate subprocess lifetime limits prevent a single hanging child from indefinitely withholding a receipt when the OS can terminate it. They do not certify driver-level safety.

## Acceptance and open work

The dedicated path-filtered Linux/Windows workflow `GPU compute receipt (CPU gate)` compiles the experimental crate, runs library and example tests (including existing Naga validation, preset rejection, CPU fallback/absence, measured route, cancellation and watchdog), runs the CPU-only example, and uploads CSV. It does not request a GPU and has no branch-protection requirement established by this PR.

No local rustc, cargo or rustfmt; GitHub direct git DNS unavailable. Rust tests, formatting, Clippy, exact-head CI, actual GPU execution and power/peak RSS/VRAM/distribution size measurements must be recorded separately. Do not merge unverified. Intel Arc, AMD, NVIDIA, Linux physical Vulkan and Metal are **unverified** here. No performance numbers are claimed.

Integration remains: #885 and #1099 require their own exact-head checks and integration with graph evaluation and actual resident handles/fences. The desktop path needs optional GPU-free build, production cancellation/fallback and diagnostics UI verification. This example does not eliminate graph upload/readback, does not implement user-defined arbitrary WGSL, and does not resolve #163/#164/#171/#172 by itself.
