# ARCHITECTURE EVOLUTION Ω05 — Industrial GPU Algorithms

2026-11-29 JST. Base: 220d0c30b52ae1900881662f07766599eca42dcd.

## Scope
- Extend the existing `compute` boundary with deterministic integer CPU references and portable WGSL primitives; keep exact f64 CAD on CPU.
- No mandatory CUDA, C++ runtime, or new dependency. Keep the main application usable without GPU hardware.
- Separate shader execution from host scheduling; do not claim an available GPU backend until hardware dispatch and readback have been validated.
- Preserve existing `compute_policy` measured routing. Only compare end-to-end wall time including transfer and allocation. Unmeasured Auto workloads use CPU.
- Coordinate with #298 (opt-in NURBS GPU lab), #281 (mesh locality), #279 (implicit/SDF). Reuse existing `crates/sc-geom/src/bvh.rs` for CPU bounding boxes rather than creating a second geometry hierarchy.
- No changes to graph serialization, node IDs, UI, or dependency lockfile.

## Validation
This session has no Rust toolchain or GPU device. Native compilation, shader validation and timings must be performed separately; no performance claim is made. Keep the PR draft until checks and review are complete.
