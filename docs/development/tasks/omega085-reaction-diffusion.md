# Ω085: Reaction diffusion compute boundary

Start: 2026-11-29 JST. Base ab17547975373da0faecff34fb2eb3cfb9d5b12a.
Owner: ChatGPT GPT-6.2. Scope #166, later #168. #163/#175 own device/runtime, #182/#164 owns scheduling, #171 owns measured cross-device performance. #52 already added ReactionDiffusion; #48 SolidCraft geometry remains unchanged. No overlapping GPU-simulation PR found in the open PR list at start.

First unit: separate the existing Gray-Scott f64 step and restartable CPU state from the existing point-output node; maintain its seed, periodic stencil, clamp, fixed dt and port keys. Add a standalone WGSL f32 step candidate and explicit host ABI; do not label it a GPU execution path before actual adapter and shader validation. No dependency/lockfile, shared registry or save schema change. Cancellation must not publish a partial step. Preserve old graph behavior.

References (public specifications and mathematical principles only):
- https://doi.org/10.1126/science.261.5118.189 (Pearson, 1993; pattern formation, not a pixel oracle).
- https://gpuweb.github.io/gpuweb/wgsl/ (storage layout, compute dispatch and separate input/output bindings).
- https://docs.rs/wgpu/latest/wgpu/ (native adapter/device API; actual pinned version belongs to #163, not necessarily latest).
- https://www.sidefx.com/docs/houdini/nodes/sop (Houdini 22.0 SOP procedural workflow), https://www.sidefx.com/products/houdini/modeling/procedural-modeling/ (editable reproducible steps; not an equivalence claim).

Local environment: GitHub DNS unavailable; cargo/rustc absent from PATH. Use authorized GitHub connector and draft PR; local Rust, GPU and GUI tests cannot be claimed. CI status must be tied to the exact new SHA. No direct main push or unverified merge.
