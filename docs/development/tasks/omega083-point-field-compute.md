# Ω083 — GPU point/field compute

Base: `ab17547975373da0faecff34fb2eb3cfb9d5b12a` (main, 2026-11-29 JST). Follow AGENTS.md and CONTRIBUTING.md. Related #163 (merged compute contract from PR #175), #164/PR #182 (scheduler), #167 (point cloud), #171 (measurements), #132 (typed evaluation IR). No competing open GPU point-field PR found in targeted search. #48 SolidCraft kernel bridge is unrelated; leave exact CAD unchanged.

Current source: src/compute.rs is verification-only f32 vector addition. Cargo.toml uses eframe/glow; Cargo.lock lists wgpu 27.0.1 transitively, not proof of an active device backend. src/point_cloud.rs implements f64 KD-tree and a 250000-point cap; src/generative.rs implements MultiAttractor, ClosestPoint and NoiseField; src/gh_nodes.rs perlin uses u64 hashing and f64 coordinates. Preserve existing seed semantics, stable nearest-point tie order and precise outputs. Do not replace existing nodes or introduce a second scheduler.

Scope: bounded packed point kernels and CPU oracle, optional accelerator contract reusing compute types, WGSL source, fixed fixtures. Keep graph, persistence, dependencies, renderer and f64 path unchanged. Actual wgpu adapter belongs to #163/Ω082; integration and performance remain gated.

References: https://gpuweb.github.io/gpuweb/wgsl/ (storage layout, compute invocation and f32 semantics); https://docs.rs/wgpu/27.0.1/wgpu/ (locked-version API); https://www.sidefx.com/docs/houdini/nodes/sop/attribnoise.html (Houdini 22 public scalar/vector attribute noise concept only). No copied implementation or added third-party code.

Local environment lacks Rust toolchain and direct Git network access; connector GitHub operations available. Draft; no CI, GPU, or speed claims yet.
