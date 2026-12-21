# GPU preview and dynamics verification (#167, #168)

Base main: `29305e2b9b9015ac1143966cab004438eed03623`. Independent opt-in example; no changes to desktop graph, renderer, exact geometry, CPU XPBD, CCD, Cargo dependencies, root lockfile, or common GPU implementation. Reuses the existing `tools/gpu-compute` GpuEngine/execute API (native DX12/Vulkan, bounded batches and fallback), not a second device implementation.

## Scope
- #167: chunked point/mesh vertex affine transform (100k / 1M), local f64 origin, f64 reference, per-batch absolute Euclidean gate, stable output order; face normal batches from normalized local f64 edges, including degenerate triangles; rational clamped degree-(1,1) tensor-product surface patch using homogeneous numerator and denominator evaluated via existing affine GPU batches. No general NURBS/trim tessellation or renderer integration. Existing gpu-nurbs-lab remains the cubic curve experiment.
- #168: bounded pair distance kernel, deterministic open-boundary spatial cells with conservative two-cell halo, exact f64 neighbor membership, cohesion/alignment/regularized separation with GPU distance and vector-add candidates; velocity prediction and independent distance edges in a single-iteration XPBD preview frame using the existing f64 solver as the reference. Projection, pair discovery and force accumulation, state commit, contact and general cloth remain CPU. Flock bounds: 60k particles, 10M pair visits and 1M candidate pairs; no periodic/contact rules. Shared edges, multiple iterations, contact/floor route to CPU. No acceleration claim for this hybrid experiment.
- Cancellation is checked before publication. Input caps: 1M preview samples/triangles/pairs, MAX_COUNT elements per dispatch, existing XPBD 60k limit. Non-finite input and invalid patch parameters fail. Positive patch weight ratio >= 1e-4. World-coordinate output restoration incurs ordinary f64 rounding. The preview tolerance is in model units; not a manufacturing tolerance.

## Reproduction
```sh
cargo test --manifest-path tools/gpu-compute/Cargo.toml --all-targets
cargo run --release --manifest-path tools/gpu-compute/Cargo.toml --example preview_dynamics -- --cpu
cargo run --release --manifest-path tools/gpu-compute/Cargo.toml --example preview_dynamics -- --dx12
cargo run --release --manifest-path tools/gpu-compute/Cargo.toml --example preview_dynamics -- --vulkan
```

CPU CI explicitly checks out the PR head on Windows/Linux; the existing standalone workspace has no tracked lockfile, so its first Cargo resolution is not root-locked. Keep its generated lockfile alongside hardware evidence for reproducibility. Record adapter, driver, backend, initial setup, CPU oracle and end-to-end time. Repeat 0 is warmup; use median of repeats 1–5. Compare separate CPU-only and hardware runs; no GPU-only timings on CPU. Report records successful verified readback payload (32*n+64 upload, 16*n readback); failed dispatch bytes are unknown, not zero physical bus traffic. Logical allocation excludes driver overhead and is NOT measured VRAM. A failed f64 gate may still count completed transfer. Common packed f32 reference and original f64 reference both execute, so verified wall time is not a production speedup. Do not enable Auto based on this benchmark alone.

CPU-only tests include translated geometry, degenerate normals, rational analytic patch, chunk boundary, invalid/cancelled input, pinned spring, and 1000-step semi-implicit Euler free fall. Existing shader parse/validation tests run in the standalone crate. Hardware command must be run on a real adapter (software adapters rejected by existing API). The explicit GPU benchmark exits nonzero when any workload has a fallback or no verified batch; accepted hybrid frames are not fully GPU-executed physics. CPU candidate emulation tests verify formulas but are not GPU evidence.

## Remaining
No Rust toolchain, native GPU or direct clone available in the authoring environment. CI and physical hardware are unverified at submission. Remaining #167: actual GUI integration, general rational/trimmed NURBS, point filtering/bounds reductions, FPS/VRAM measurements. Remaining #168: GPU spatial hash and fully device-resident boid integration, colored/Jacobi multi-constraint XPBD/cloth, collision detection, longer GPU stability and energy measurements. Do not close either issue. Related drafts #1175 (mesh LOD), #1147 (nearest-grid), #1148 (CPU simulation), #1125 (implicit fields), #885/#1193 (common compute) are not modified. #162 CCD and precise CAD/FEA remain unchanged.
