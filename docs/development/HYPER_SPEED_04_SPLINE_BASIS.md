# HYPER SPEED Ω04 — spline basis evaluation

- Base: `b7cce51949ef229eb655bd004d87ee9880d739ac` (2026-11-29 JST).
- AI: ChatGPT GPT-6.2. Scope: `crates/sc-geom/src/spline_space.rs`, focused regression/benchmark and upstream change record. Existing #235 modifies `bspline.rs` numeric guards; #220 adaptive tessellation, #224 mesh BVH, #221 SubD, #153 certified intersection. Do not overwrite them.
- Reuse the vendored SolidCraft implementation (MIT OR Apache-2.0; Melt3D revision `7f18150`, see `docs/SOLIDCRAFT_CHANGES.md`). No new dependencies.
- Share Cox–de Boor subproblems across adjacent active basis functions, preserving arithmetic, endpoint side, repeated knots and derivative conventions. Test against original per-basis recurrence and an analytic case. Include release benchmark with matching inputs.
- Local Rust/Cargo unavailable, Git clone DNS failure. CI required; no unverified merge or claimed Rust speedup.
