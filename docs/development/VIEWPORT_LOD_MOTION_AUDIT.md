# Viewport LOD motion integration audit

## Scope / coordination

- Start main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.
- Existing canonical LOD selection: Draft #1192 at `eded8f60e06e82da96bc6a546ea86652171f9d64`. Its original base was `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5` (2 ahead / 6 behind start main).
- The integration branch contains #1192 as a second parent; do not merge this and #1192 as two competing implementations. #1192 remains untouched. Ported its existing selection patch, preserving main's newer raster phase timing and digest instrumentation, and applied the two exact rustfmt fixes reported by Check run 47936603819. No new mesh simplifier, scene cap, culling, raster kernel, or geometry changes.
- #1175 owns scene sampling/streaming, #1196 asynchronous scene adoption, #1198 block culling, #1519 native preview LOD, #1517 adaptive shading/frame-budget recovery. Reviewed their actual file patches; none were incorporated or edited. The sample-exact path is full retained-scene quality even during motion, so no second temporal shading policy/hysteresis is added. Recheck #1517 when integrating it later.
- Refs #167 and #1380, partial only. Keep both open.

## Failure mechanism and coverage

Main's dense-scene (>100,000 retained faces) screen-space LOD discarded three out of every four sub-point faces based on global triangle index. A sole small object at index 1 could be removed even when it covers a raster sample; moving across the threshold repeatedly changed the submitted face set. Raster sample-exact selection eliminates **LOD-induced** loss: only faces that cannot contribute at the current raster pixel centers are omitted; other triangles retain original shading and depth order. Painter/wireframe and rectangle selection retain all scene faces. Natural raster aliasing and changes caused by camera movement itself are not eliminated; source mesh faces omitted by the existing 200k cap are outside the guarantee.

The new regression fixtures run the actual CPU projection, not a replacement renderer:

1. 100,001 retained faces, orthographic at 1x and perspective at fractional DPI; an isolated visible foreground face at index 1 repeatedly crosses the one-raster-pixel boundary while panning. Modify a vertex during the sequence, stop at identical camera state, compare every RGBA pixel and resolved pick-owner against full-detail projection at every step. Check the center foreground sample stays visible and the fixture actually selects fewer submissions.
2. Headless egui previous-scene display (pending evaluation route); invoke actual viewport zoom/pan and orbit math across frames, inspect the uploaded raster texture and resolved owners against full-detail projection, then stop and assert cached full-quality texture is reused with no new upload. This is not a native pointer-device or actual graph-worker test.
3. Painter and wireframe retain the micro face across repeated zoom thresholds. Parent tests also cover rectangle selection and nonfinite/boundary inputs.

## Validation / handoff

Run `cargo fmt --all -- --check`, `cargo clippy --all-targets --locked -- -D warnings`, and `cargo test --all-targets --locked`. Focused: `cargo test --locked --bin NODES lod_tests -- --nocapture`. Existing pending-preview tests should also be run. This environment has no cargo/rustc/rustfmt, DNS for direct GitHub clone failed, and no Windows or physical GPU. GitHub connector source/patch review is not execution. Exact-head CI results must be recorded in the Draft PR; no measured performance or physical rendering claims.

Windows manual follow-up: release build on base and integration head, 100k and 200k retained faces, 100% and 125/150% scaling; alternate wheel zoom, orbit, pan and slider edits for 30s each, then idle. Record OS, GPU/driver, full SHA, model, raster resolution, lost-visible-face incidents, resolved owner and pixel mismatch against full retained scene, p50/p95 frame times, and screenshot/video of stop recovery. Real raster aliasing, asynchronous graph-worker adoption and #1517 shading recovery need separate checks. Keep Draft until exact-head checks and hardware evidence are available.
