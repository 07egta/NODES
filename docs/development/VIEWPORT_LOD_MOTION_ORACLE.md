# Viewport LOD motion regression / independent handoff

Base main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. Related production Drafts: #1192
(sample-exact raster LOD and full retained painter/rectangle geometry), #1175
(scene sampling), #1196 (async scene adoption), #1517 (interactive shading
recovery), #1519 (native preview tessellation), #1198 (culling).
Do not create a competing production LOD selector or change those PRs here.
This is a main-based test-only contribution, not an implementation of
hysteresis, asynchronous adoption, mesh simplification or culling.

Post-publication overlap check found earlier Draft #1796, stacked on
#1192, which owns candidate-side geometry update/adoption, projection
quality, fractional DPI and painter tests plus parent formatting fixes.
This PR is the main-based legacy baseline and actual RawInput wheel
handler replay only. Do not replace #1796 or duplicate its adoption
fixtures. The two test modules append at the end of viewport.rs; keep
both declarations only if the integrated review finds them useful.

## Root cause (source inspection)

The main viewport enables LOD above 100,000 retained triangles. In
`project`, `skip_tiny` discards every non-multiple-of-four index when both
logical screen extents are strictly below one point. `screen_geometry`
uses the same predicate. A visible face at index 1 can be dropped even
when it covers a real raster sample; the index does not encode coverage
or node identity. Camera projection caching includes camera state but no
idle recovery state. A stopped subpixel face can therefore stay absent.
The 200,000 retained-scene cap is separate and unchanged.

#1192 already owns replacement of that predicate with a sample-exact
raster test; its stated quality target is full retained-scene colour and
resolved owner equality on every frame, not just after a dwell. Its
painter and box selection use all retained faces. This is a stronger
target than smoothing a lossy threshold, but not a guarantee of source
mesh visibility beyond the cap or anti-aliasing of naturally subpixel
geometry.

## Reproduction and oracle

`src/viewport.rs::lod_motion_oracle_tests` installs a synthetic retained
scene: a selected face (node 42) at index 1 in a 100,001-face scene, with
all other faces offscreen. The same face alone supplies a full-detail
reference with LOD disabled by scene size. The fixture derives the
sample location from the actual warm projection, sets the 0.8-unit face
to cross the one-point threshold, and sends six alternating Ctrl+wheel
events through egui RawInput. It runs in orthographic and perspective
projection, first through show_previous (pending evaluation display)
and then twice with the unchanged live snapshot and stationary camera.
It checks that the oracle contains a visible face on every frame, the
threshold is crossed in both directions, resolved raster owners and
picking match every frame, and a fresh final projection matches the
reference RGBA. The pending flag is simulated; this is not a graph
evaluator integration test, actual display capture or a GPU benchmark.
The final RGBA check is a fresh projection; the cached display is
checked through its raster ownership and texture presence.

Run from repository root:

```powershell
cargo test --locked --bin NODES lod_motion_sparse_oracle_is_visible_during_zoom_and_after_idle
cargo test --locked --bin NODES lod_motion_dense_legacy_baseline_or_fixed
cargo test --locked --bin NODES lod_motion_dense_matches_full_detail_during_zoom_and_after_idle -- --ignored --nocapture
```

The normal-suite dense characterization accepts only the known legacy
missing frames (0, 2, 4, 6, 7, 8 with a mismatched final RGBA) or exact
reference equality. It does not establish acceptance of the fix.
The third test is deliberately ignored by the normal suite on legacy
main: it is a strict regression test expected to fail until #1192 (or
an equivalent reviewed production fix) is integrated. Remove its ignore
attribute after it passes on the integrated exact SHA. Do not weaken
the oracle or count a skipped test as a pass. This PR does not provide
a second fix. The expected low/high logical widths are approximately
0.96/1.04; these are derived values, not a measured trace.

## Validation and physical-device gate

No local Rust/Cargo or GitHub DNS was available in the editing
environment. Tests, formatting, clippy, and build are not locally
executed. See PR CI update for exact-head results. Candidate #1192
head `eded8f60e06e82da96bc6a546ea86652171f9d64` Check run
[47936603819](https://github.com/07egta/NODES/actions/runs/47936603819)
failed Linux Check formatting; Windows was skipped. No candidate
runtime result is inferred.

On a Windows Intel Arc/Core Ultra laptop, compare main and the final
integrated SHA at the same window size and DPI (100%, 150%, 200%):
- Open a retained dense mesh and a distinct small selected object.
- Alternate small zooms across the threshold, orbit and pan continuously,
  then stop at both sides; capture a video and a stationary screenshot.
- Repeat during parameter edits with a previous snapshot shown, after
  adoption of the new snapshot, and with a deliberately empty new result.
- Check orthographic/perspective and painter/wireframe, surface picking,
  no stale node after a genuinely empty result, and no avoidable missing
  face relative to a same-camera full retained-scene reference.
- Record exact SHA, OS, GPU/driver, resolution/DPI, render mode,
  fixture, frame-time distribution and observed defects. Do not
  substitute a Linux headless test for this gate.

Physical Windows/GPU verification: not performed. No FPS or memory
improvement claimed. Do not merge this Draft or close #167.
