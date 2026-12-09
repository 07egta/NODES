# Stock 3D viewport point-pick baseline

Baseline main: `ce63f51c848f4d91eea199396165a292f2e11f2d`.

This fixture calls the existing `Viewport::project`, `Viewport::element_at` and `Viewport::pick` in the desktop binary. It does not replace or reimplement the picker or BVH. The fixture inserts deterministic prepared world triangles, points and segments; it does not measure graph evaluation, scene building, tessellation, LOD generation, CPU raster creation, frame presentation, mouse event dispatch or node-canvas wire picking.

## Workloads

| Scenario | Retained primitives | Distinct node owners | Path |
|---|---|---|---|
| Many faces | 100, 1,000, 10,000 | one per triangle | raster and painter |
| Dense mesh layers | 10,000, 100,000, 200,000 | two | raster and painter |
| Points | 100, 1,000, 6,000 | one per point | overlay scan |
| Curves | 100, 1,000, 18,000 | one per segment | overlay scan |

The face fixture uses a 1024 x 832 logical-point viewport, one pixel per point, orthographic camera, fixed triangle coverage and disjoint cells. Dense layers have analytically known near/far owners (43 and 42) with alternating submission order; owner 43 must win. Face triangles are 2 points wide/high, so the current subpixel LOD does not drop them. Projection count is asserted against requested count. The face hit is at (0.5, 0.5) inside each triangle and the miss is at (1.5, 1.5) outside it. Overlay workloads use separated 20-point cells, 3024 x 2424 logical points, with no raster surface; point/curve distance tests are independent of painter/raster mode. Node owner 0 is intentionally included in distinct-owner scenarios.

Each case checks up to 128 evenly spaced cells (first and last included), hit and miss per cell, plus background and outside-viewport queries. The oracle uses fixture coordinates and depth/order, not the raster owner buffer or a second picker. Checks both owner and element kind before and after timing. During nine alternating, rotated query rounds each actual pick is checked after the timer stops; any mismatch fails the test instead of reporting a misleading pass. Reports separate hit, inside miss and outside-viewport miss p50/p95/p99/max in ns and sample count. An empty timer/black-box floor is reported but not subtracted; sub-microsecond numbers can be dominated by clock overhead. Outside-viewport samples are only nine per scenario, so their tail percentiles are descriptive. This is a warm completed projection, not end-to-end click latency. Mesh layers represent two preview-node owners, not independent CAD ObjectIds or individual triangle selection.

## Reproduce

Run the ordinary correctness smoke test (small cases) and manual release benchmark from the candidate checkout:

```sh
git rev-parse HEAD
rustc -Vv
cargo test --locked --bin NODES stock_viewport_pick_oracle_smoke
cargo test --release --locked --bin NODES stock_viewport_pick_latency_baseline -- --ignored --nocapture --test-threads=1
```

Record full stdout, operating system/version, CPU model, RAM, power mode, Rust version, SHA and whether other jobs were active. On Windows PowerShell, use `Get-CimInstance Win32_Processor | Select-Object Name,NumberOfLogicalProcessors` to record CPU; on Linux, use `lscpu`. Repeat on an otherwise idle Windows laptop, with the same release profile. The benchmark does not exercise the GPU. Separate actual UI click-to-selection latency and projection/frame timings from the above numbers.

## Status and coordination

Local native Rust benchmark: **not executed** (cargo/rustc/rustfmt absent, GitHub clone failed DNS in this runtime). No latency, accuracy percentage, speedup or native CI success is claimed before execution. Exact candidate SHA and CI observation belong in the Draft PR description. No new workflow/dependency, production algorithm or release configuration changes. Existing #975 owns an alternative projected index and its own comparison; this fixture is for current main without that PR. #1018 selection modes, #1801/#1803 independent CAD selection, #1192/#1198 projection and rendering, #1818/#1969 canvas hit testing are excluded. Keep draft until exact-head CI and actual release measurements are available.
