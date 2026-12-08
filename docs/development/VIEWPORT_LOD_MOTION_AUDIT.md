# Viewport LOD motion integration audit

## Scope / coordination

- Start main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.
- Canonical LOD selection: Draft #1192 at `eded8f60e06e82da96bc6a546ea86652171f9d64`. Its base was `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5` (2 ahead / 6 behind start main). The integration branch preserves its commit ancestry; the original PR is untouched.
- The initial merge preserved newer main's opt-in raster phase timing and digest instrumentation and applied the two rustfmt fixes reported by Check run 47936603819 (Linux fmt failure; Windows skipped).
- Before publication, new overlapping Drafts #1796 (head `8c6e2a599d8d7b13d74f7a56c721e02b953ca888`) and #1807 (head `3b0e1c71dae1ca94fa63f414ac69ccca9ecd8edc`) appeared. The independent test prototype in this branch was removed from the final tree in favor of those earlier PRs. Both are integrated by ancestry, not rewritten or replaced. This main-based integration review candidate is **not** another independent LOD implementation. Do not merge all of these PRs separately; coordinate one integration path after review.
- #1796 supplies continuous zoom, pan phases, perspective/fractional DPI, actual shared geometry snapshot editing, previous-scene display, idle cache and painter tests. #1807 adds real egui Ctrl+wheel replay with an independent sparse reference. Its known-failing legacy dense test is enabled only on this integration candidate so the ordinary suite can attempt the strict assertion against the corrected implementation. The original baseline PR is unchanged.
- Unique additional verification here: #1796's headless frame fixture compares the actual viewport texture upload RGBA to the same-frame full retained-scene reference, rather than just checking that an upload happened. Check both pixel data and resolved pick owner IDs, not raw owner indices.
- #1175 owns scene sampling/streaming, #1196 asynchronous scene adoption, #1198 block culling, #1519 native preview LOD, #1517 adaptive shading/frame-budget recovery. Their actual file patches were reviewed; none were incorporated or edited. No new mesh simplifier, scene cap, frustum culling, raster kernel or geometry changes. Refs #167 / #1380, partial only.

## Cause and quality guarantee

Main's dense-scene (>100,000 retained faces) screen-space LOD discarded three out of four sub-point faces based on global triangle index. A small visible object could disappear even when a face covers a raster sample; crossing the threshold could repeat this loss. #1192's sample-exact selection keeps all triangles contributing to raster samples, while painter/wireframe and rectangle selection retain all scene faces. The desired contract is full retained-scene sample quality even during camera motion, not a second temporal hysteresis implementation. A stopped camera should already have full retained-scene quality, so a new upload is unnecessary when nothing changes. Natural raster aliasing and omitted source faces beyond the existing 200k retained-scene cap are outside the guarantee.

## Validation and handoff

Run `cargo fmt --all -- --check`, `cargo clippy --all-targets --locked -- -D warnings`, and `cargo test --all-targets --locked`. Focused: `cargo test --locked --bin NODES lod_motion -- --nocapture` and `cargo test --locked --bin NODES lod_tests`. Run existing pending-preview tests too. Local cargo/rustc/rustfmt unavailable; direct GitHub clone failed DNS. No native Windows or physical GPU, and no measured FPS or physical image claim. Exact-head CI results belong in the Draft PR.

Windows follow-up: release build on base/candidate at 100k/200k retained faces, 100/125/150% scaling. Alternate wheel zoom, orbit, pan and slider edits for 30s each, then idle; record OS, GPU/driver, full SHA, model, raster resolution, missing-visible-face incidents, pixel/owner mismatch against full retained reference, p50/p95 frame times, screenshots or video. Actual graph-worker adoption and #1517's shading recovery remain separate checks. Keep Draft until exact-head checks and native evidence are available.
