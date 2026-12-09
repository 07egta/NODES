# Ω04 — Warp-inspired portable GPU compute (phase 1)

Base: 220d0c30b52ae1900881662f07766599eca42dcd. Independent implementation, no copied upstream source and no CUDA/Python dependency. The desktop executable, root Cargo.lock, existing exact f64 geometry, and evaluation scheduling are unchanged.

## Source audit and design

- [Warp README](https://github.com/NVIDIA/warp/blob/main/README.md): CPU/GPU kernel launch/JIT separation. Here: typed Rust operation descriptor plus static WGSL, no Python JIT or CUDA.
- [Warp temporary buffer](https://github.com/NVIDIA/warp/blob/main/warp/native/temp_buffer.h): stream-aware scratch lifetime. Here: single-flight retained buffers, map completion before reuse; retire on abandonment/failure.
- [Warp BVH](https://github.com/NVIDIA/warp/blob/main/warp/native/bvh.h) and [hashgrid](https://github.com/NVIDIA/warp/blob/main/warp/native/hashgrid.h): bounded spatial traversal and cell indexing. These are next phases, not implemented; a candidate must never silently exclude a true f64 intersection.
- [Warp Apache-2.0 license](https://github.com/NVIDIA/warp/blob/main/LICENSE.md). No source copied.
- [wgpu v27.0.1 Device API](https://github.com/gfx-rs/wgpu/blob/v27.0.1/wgpu/src/api/device.rs), [wgpu Apache license](https://github.com/gfx-rs/wgpu/blob/trunk/LICENSE.APACHE), Naga WGSL validation through the wgpu project. Portable DX12/Vulkan, no optional GPU features required; actual adapter coverage not yet tested.
- [Monstertruck buffer handler](https://github.com/virtualritz/monstertruck/blob/master/monstertruck-gpu/src/buffer_handler.rs), [Apache-2.0 license](https://github.com/virtualritz/monstertruck/blob/master/LICENSE): typed slices/strides and explicit copy sizes. Reimplemented packing with 16-byte vec4 storage stride, separate 64-byte uniform, no source copied. Check file-level notices before future direct ports.

## Implemented

Standalone opt-in native Rust library and benchmark at tools/gpu-compute. One reusable compute pipeline and four fixed-capacity buffers plus uniform/bind group per device. Five operations: vector add; affine points (also mesh deformation/point cloud transform); pairwise distance; triangle normal from edge vectors; sphere signed distance. Each is independent per item. Inputs must already be local f32; output is for preview only. No topology, exact decisions, arbitrary implicit fields or surface sampling. CPU reference computes f64 from those inputs and validates every component. Wrong shape, nonfinite output, excessive error, readback/driver failures, capacity excess fall back to CPU; cancellation never publishes values. Missing adapter can be represented as None; the CLI explicitly logs initialization failure.

Readback completion uses callback plus polling on the calling worker, not on GUI. Cancellation is checked while waiting and in CPU verification. Submitted GPU work is not forcibly interrupted; a timed-out or abandoned session is retired, no reuse. Driver initialization/submit can still block inside the driver. No multiple concurrent jobs, resident cross-kernel graph, persistent driver pipeline-cache blob, or hard OS-level watchdog. Logical live GPU allocation is 64*N+64 bytes (16 bytes each for input A/B, output, and staging; uniform 64). For 262144 items this is 16777280 bytes, excluding driver allocations, queue staging, and host memory. Per successful dispatch planned transfer: 32*N+64 upload, 16*N download. The benchmark prints planned transfer for attempts, not measured physical PCIe traffic.

## Integration and validation

- Existing src/compute.rs trait is exercised in this standalone workspace by a path module; types are not yet linked with the desktop process. Preserve the existing compute_policy (exact CAD -> CPU, auto requires measured wall-time gain). Full CPU verification on every call is a correctness lab, not an automatic speed path.
- PR #238 improves vector-add bitwise determinism; Windows/Linux checks were successful for its head at audit time, but exact current-main merge candidate has not been independently verified here. Do not bypass queue/review gates.
- PR #298 contains the rational NURBS sampling experiment on wgpu 27.0.1. Reuse that evaluator after its independent compile/hardware verification; no duplication or merging here. PR #220 adaptive surface meshes, #281 mesh locality, #307 point cloud, #279 SDF work are related. Do not alter these concurrent branches.

Run from repository root:
```sh
cargo test --manifest-path tools/gpu-compute/Cargo.toml
cargo fmt --manifest-path tools/gpu-compute/Cargo.toml --check
cargo clippy --manifest-path tools/gpu-compute/Cargo.toml --all-targets -- -D warnings
cargo run --release --manifest-path tools/gpu-compute/Cargo.toml -- --cpu
cargo run --release --manifest-path tools/gpu-compute/Cargo.toml -- --vulkan
cargo run --release --manifest-path tools/gpu-compute/Cargo.toml -- --dx12
```
The Naga test is a no-device WGSL syntax/validation gate. CPU regression tests cover five operations, degenerate normals, invalid input, limits, cancellation, uniform layout, and candidate validation. Existing vector contract tests also compile into the lab. CLI performs warm-up plus five recorded samples per operation/size, counts 1/63/64/65 for dispatch tails, 4096/65536/262144 for throughput. Report CPU time, GPU wall time (upload+dispatch+readback), validation time, verified end-to-end, max component error, logical allocation. GPU wall time alone is not user-visible speedup; CPU verification is mandatory. Run on Intel Arc, AMD, NVIDIA and no-GPU systems and archive exact driver/adapter/build metadata. No software adapter counts as hardware evidence.

**Status:** local Rust/Cargo and Git clone DNS unavailable in authoring environment. No Rust compile, WGSL validation, hardware run, timing or physical memory measurement executed. No speedup or cross-vendor compatibility claim. Draft until standalone dependency lock resolution, formatting/lint/test and exact merge-candidate checks pass. Root CI does not by itself test the independent workspace.

## Next phases

1. Connect validated backend to the existing evaluator worker through a shared crate/interface; keep headless CPU startup independent of wgpu. Use generation IDs and cancellation, add initialization watchdog strategy. Resolve and commit standalone lockfile; CI on Windows/Linux.
2. Merge NURBS lab logic after validation; use model-local origin and parameter normalization, reject collapsed knots; CPU verifies tessellation error and all exact CAD decisions.
3. GPU-resident batch graph with bounded buffer lease pool, reuse intermediate buffers and compare end-to-end transfer costs. Asynchronous multi-job scheduling with fence/generation validation and bounded in-flight bytes.
4. Conservative BVH/hashgrid candidate searches, raycast and collision broad phase with outward-rounded bounds, overflow signals, bounded traversals and exact CPU narrow phase. GPU cannot decide a topology edit or silently discard candidates.
5. Spatial/point-cloud and general field kernels, real GPU profiling/VRAM telemetry and device-loss/cancel soak tests. Auto mode only with measured total benefit, not theoretical throughput.
