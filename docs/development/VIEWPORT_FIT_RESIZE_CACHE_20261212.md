# Viewport camera fit / resize / repeated-fit cache (Draft)

Baseline main: `60eee7468035ee78ea22f3cf95b4f2e17138fbb6` (2026-12-12 JST).

## Findings and changes

- The current camera's full-scene fit is derived from the viewport aspect ratio.
  Changing a tall viewport to a wide one previously replaced last_size without
  expanding the span: a fully framed tall object could be clipped. Reuse the
  existing framed_bounds/preserve_framing policy on size changes; expand only
  when the whole scene satisfied the previous fit margin. Do not shrink the
  span, move the target, alter a close-up, or rebuild geometry. Deferred explicit
  fits retain priority. This is an intentional conservative resize policy, not
  an assertion of Rhino's exact resize behaviour.
- The fixed 6 logical-point camera center offset placed the target outside a
  viewport shorter than 12 points. Cap the offset at 10% of height; normal
  viewports >=60 points retain the original offset. Projection and snap both
  consume the same camera in logical points.
- Repeated Fit with identical target/span bit patterns retains the projection.
  The existing full projection hash (scene generation, camera, rect, display
  flags, raster scale) still governs real changes. No new selection state,
  Undo/Redo, geometry, GPU renderer or persistence code.

## Existing integration

Main contains merged #1017 (camera navigation), #933 (3D snap candidate engine).
Object snap is a hint, not a committed CAD editing point; CPlane integration
#1171 and near-limit snap #1469 are still open. #1419 owns exact isometric
preset; #1161 owns touch; #925 owns orientation cube; #1669 owns collapsed
preview cache and layout fixtures (its actual patch does not adjust framing);
#1875/#1877 own independent CAD bounds framing; #1937 owns grid visibility.
Do not duplicate #1192/#1796/#1807 (LOD), #1198 (culling), #1196 (scene
adoption), #975 (picking), #1651 (DPI), or the existing frame-scaling fixture.
No unmerged prerequisite is added by this PR. These PRs may share source
files and need reconciliation before integration.

Current desktop path: software CPU depth raster in src/viewport.rs and
src/raster.rs, then egui texture composition. Retained faces capped at
200,000; LOD threshold 100,000; raster cap 1,500,000 pixels. This is not a
GPU-resident geometry/instancing renderer. Prototype/lab results are not
native Arc performance. At raster cap, the logical RGBA and owner vectors
each contain 6,000,000 bytes; depth scratch contains 6,000,000 bytes and is
already pooled. Avoiding the redundant raster avoids constructing the first
two vectors and resetting depth for that frame; this is source-derived
payload arithmetic, not an RSS/VRAM reduction claim.

## Verification

Independent Python arithmetic model (not Rust, no timings):
front view of bounds [-1,-2,-50]..[1,2,50], tall 100x1000 to wide
1000x100 points, center offset 6. Orthographic span 15.2 -> 152;
perspective span 16.2 -> 153. In both projections, old wide view contains
0/8 corners (y -272.947..384.947), candidate contains 8/8 (y 23.105..88.895).
The independent short-height matrix (2, 8, 24, 60, 400 points) also keeps
all corners in view using the capped center offset. Source-derived
arithmetic only; native Rust fixtures have not executed in this environment.

Native commands, exact checkout:

```powershell
git rev-parse HEAD
cargo fmt --all -- --check
cargo test --locked --bin NODES camera_navigation::tests -- --nocapture
cargo test --locked --bin NODES repeated_fit_reuses_projection_and_texture -- --nocapture
cargo test --locked --lib object_snap -- --nocapture
cargo test --locked --bin NODES camera_resize_and_logical_dpi_preserve_feature_snap_coordinates -- --nocapture
cargo test --release --locked --bin NODES benchmark_repeated_fit_cache -- --ignored --nocapture --test-threads=1
cargo test --release --locked --bin NODES benchmark_viewport_frame_scaling -- --ignored --nocapture --test-threads=1
```

An additional adapter-level regression builds a source polyline and exact
circle through the real preview scene and queries endpoint, midpoint,
center and legacy XY grid through ViewportSnap using the actual fitted
camera before/after aspect change. Both projection modes, four synthetic
physical-to-logical DPI conversions (100/125/150/200%), expected owner
and world coordinate, screen agreement and current approximate-grid label
are checked. This is not native Windows DPI/input replay; no CPlane support
or precision claim beyond these fixtures.

New fixture alternates explicit forced invalidation (former Fit behavior)
with actual cached Fit using identical camera, geometry and resolution;
asserts texture delta 1 vs 0, identical projection hash, unchanged scene
generation and exactly one scene build. The opt-in paired benchmark uses
8,192 / 32,768 / 199,712 source triangles; 21 samples per arm, raw/p50/p95
CPU wall time including fit, egui and tessellation. It does not measure
actual GPU upload or displayed FPS. Ordinary Check only runs the smoke
test, not the ignored benchmark.

Physical Windows Arc/16 GB: follow VIEWPORT_FRAME_SCALING_BENCH.md native
fixture commands. Capture same scene, driver, power state, 100/125/150/200%
DPI and window size before/after, 30 warmup and >=300 consecutive presents
during orbit; use separate repeated-Fit and idle sequences. Record native
PresentMon p50/p95/max, process working set and private bytes sampled at
the same cadence, GPU adapter/budget/shared memory via supported counters.
Use 16.667 ms as 60 FPS budget, not a claimed result. Verify actual camera
orbit/pan/zoom and projection switches, short preview resize, endpoints,
midpoints, circle centers and visible XY grid at matching logical aperture.
CPlane arbitrary/named/rotated planes are blocked on #1171; do not label as
verified. Native CAD point placement is outside the current snap hint.

Local Rust/Cargo/rustfmt absent; direct git DNS failed; no native Windows
or Arc execution. No measured CPU frame time, native FPS, working set or
VRAM before/after. Check exact-head CI separately. Keep Draft; no merge.
