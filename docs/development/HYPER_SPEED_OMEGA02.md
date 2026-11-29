# HYPER SPEED Ω02 — GPU Computing

2026-11-29 JST / AI: ChatGPT. Scope: isolated native Rust/WGSL adapter probe; related #163–#172. #175 and #182 are merged; #238 is an active draft owning compute.rs and engine.rs, so do not modify those files. Reuse their CPU reference and policy without duplicating implementation. No main write or change to GUI rendering.

Local rustc/cargo unavailable and direct git DNS failed. Root lock cannot be regenerated here. First build a standalone workspace with pinned wgpu 27.0.1 (already represented in root lock), bounded native dispatch and CPU-reference verification. Do not activate in desktop or merge until toolchain, feature/lock/dependency audit, required CI and native GPU validation succeed. Intel Arc, CPU/GPU timings, and non-vector kernels are not yet verified. No speedup claim.
