# 3D viewport frame scaling benchmark (Draft; do not merge)

Pinned starting main: `ce63f51c848f4d91eea199396165a292f2e11f2d` (2026-12-09 JST).

## Scope and overlap

Current `src/viewport.rs` uses a CPU software depth raster into an egui texture;
eframe/glow composites the GUI. The 200,000 retained-face cap, 100,000-face
LOD threshold and 1,500,000-pixel raster budget remain unchanged. There is no
new renderer, LOD, instancing, GPU path, evaluator or production setting.
Only a cfg(test) module declaration is appended to the existing source.
The independent Windows measurement workflow does not edit shared Check.

Reviewed #1192 (LOD), #1198 (culling), #1196 (scene adoption), #866 (raster
allocation), #1517 (shading budget), #1796/#1807 (LOD correctness), #1531
(native GL prototype), #801 (stock edit latency), #1839 (GL pipeline/present
audit, already in base). This measures count scaling on unmodified main,
not a comparison of those implementations. No unmerged dependencies.
Search coverage is targeted, not a complete audit of every PR.

## Workload

One flat 100 x 100 mm square, divided into a uniform grid, two consistently
wound triangles per cell. Split the same cells into disjoint tiles for the
object-count sweep; each tile is one mesh/PreviewItem with a distinct source
node ID, not a new independent CAD object model. Vertex duplication at
tile boundaries and scene bookkeeping are inherent to this partition.

| Sweep | Preview items | Source triangles | Predicted retained triangles |
| --- | ---: | ---: | ---: |
| Triangle | 1 | 512 | 512 |
| Triangle | 1 | 8,192 | 8,192 |
| Triangle | 1 | 32,768 | 32,768 |
| Triangle | 1 | 100,352 | 100,352 |
| Triangle | 1 | 131,072 | 131,072 |
| Triangle | 1 | 199,712 | 199,712 |
| Triangle | 1 | 204,800 | 102,400 |
| Objects | 1 | 32,768 | 32,768 |
| Objects | 16 | 32,768 | 32,768 |
| Objects | 256 | 32,768 | 32,768 |
| Objects | 1,024 | 32,768 | 32,768 |

At 204,800 input faces, the existing per-mesh ceil-stride is 2. The resulting
102,400 retained faces are a source-derived prediction, not an observed
render result. Raster-submitted count may be lower because existing
projection/LOD rejects faces. It is counted from the actual raster owner
table, not confused with retained/source count or unique visible pixels.

## Headless release measurement

From a clean exact-head checkout, with the pinned toolchain used in Check:

```powershell
git rev-parse HEAD
rustc --version --verbose
cargo test --release --locked --bin NODES viewport_frame_scaling_fixture_smoke -- --nocapture --test-threads=1
cargo test --release --locked --bin NODES benchmark_viewport_frame_scaling -- --ignored --nocapture --test-threads=1
```

Fixed 800 x 600 logical-point screen, 1.0 pixels/point, orthographic camera,
span 180 mm, dark theme, grid off, no overhang, default accurate depth.
Scene fixture allocation and font/context warmup are outside the first
measurement. First frame includes scene adoption, bounds, normals, diagnostics,
projection/raster, egui CPU texture bookkeeping and tessellation. Idle uses
the identical shared Arc and camera. Orbit changes yaw by 0.005 radians
each frame, keeping geometry, pitch, span and resolution unchanged. Each
phase has 3 untimed warmups and 21 recorded frames. A single initial scene
sample is not a distribution. Use at least three independent executions
and alternate case order in a future follow-up if drift is material.
The test runs cases in the documented ascending order.

JSON per case includes source/retained/submitted triangles, item count,
actual raster size, scene reduction, cache reuse assertions, per-frame raw
update/tessellation/combined CPU time, p50, nearest-rank p95, max and counts
over 16.667/33.333 ms CPU budgets. No timing threshold is a test gate. The
actual viewport call and egui tessellation run; **GPU upload/submission,
presentation, VSync, native window events and display FPS are not measured**.
CPU frame budget is only a lower-bound-style CPU workload indicator, not
proof of 60 FPS. Flat patch results cannot represent arbitrary overlapping,
curved, textured or highly occluded scenes. Initial scene build may cost
more with tile count; cached projection is expected to depend chiefly on
retained triangles. Both hypotheses need measurements.

The dedicated workflow uses an exact PR-head checkout on windows-2022 and
archives environment, raw log and 11 JSONL rows. It is headless, even if a
virtual adapter is reported. The regular Check smoke test is structural
and uses only small cases; neither CI run certifies Intel Arc.

## Native Windows / Intel Arc (separate evidence)

On the physical machine, generate synthetic OBJ + .morph fixtures with the
same patch topology using the existing ImportMesh and Output nodes. The
exporter creates a new directory only, stores absolute OBJ paths, and
reloads/evaluates each project to verify mesh counts before reporting success.

```powershell
$env:NODES_VIEWPORT_FIXTURE_DIR = Join-Path (Get-Location) 'viewport-fixtures-new'
cargo test --release --locked --bin NODES export_viewport_scaling_native_fixtures -- --ignored --nocapture --test-threads=1
cargo build --release --locked --bin NODES
Get-CimInstance Win32_OperatingSystem | Select-Object Caption,Version
Get-CimInstance Win32_Processor | Select-Object Name,NumberOfCores,NumberOfLogicalProcessors
Get-CimInstance Win32_VideoController | Select-Object Name,DriverVersion
Get-FileHash target/release/NODES.exe -Algorithm SHA256
```

Each case directory contains a same-name .morph and its OBJ files. Leave
them in place. Start the real app with the fixture path as the positional
argument (do not use --software-rendering for the Arc run). For example:

```powershell
target/release/NODES.exe --ui-profile viewport-triangles-128-1.json viewport-fixtures-new/triangles-128-1/triangles-128-1.morph
```

Use a fresh profile path. Profile output on normal exit records CPU update
and update-start intervals including idle, not GPU frame time. The native
app defaults to VSync on and its graph canvas and selection styling differ
from the headless fixture. Match window size, DPI, preview panel size,
completed-output filter, camera fit/iso preset, accurate depth on, grid
off, printer off, power/thermal state and monitor refresh rate. Wait for
evaluation completion before capture; do not measure file import. Keep
the graph canvas and inspector configuration constant and note that
increasing items also increases graph nodes in this native comparison.

For physical present intervals, use an external untraced PresentMon capture
of NODES.exe (see main's render pipeline trace audit #1839), verifying
single process/swapchain and adapter/driver actually used. Record the tool
version, exact command, capture window, 30 warmup frames, at least 300
consecutive presents during continuous camera orbit (no idle gaps), and
3 repetitions per case. If GL presentation is unavailable to PresentMon,
record unavailable rather than substituting CPU update times. Report p50,
p95, max and number over 16.667/33.333 ms, along with raw CSV and the fixture
project hash. Present intervals include VSync/scheduling and are not GPU
execution time. For GPU execution metrics use a supported GPU trace on the
same adapter as a separate measurement; do not infer them from present
intervals. Keep idle capture separate because app updates may stop.

## Results / limitations

Local execution environment: Linux x86_64, KVM, Intel Xeon Platinum 8573C,
5 visible logical CPUs; no Rust/Cargo on PATH, no /dev/dri, direct GitHub
clone failed DNS resolution. GitHub connector was used to edit a branch.
An independent Python stdlib arithmetic/coverage check ran locally:
11/11 cases cover exactly side^2 disjoint cells and 10,000 mm^2; source
face counts, tile counts and source-derived cap predictions agree with the
table. It did not execute Rust or any renderer; no timings were taken.

| Evidence | Status |
| --- | --- |
| Independent workload arithmetic and coverage | 11/11 passed |
| Rust build / fixture smoke | Not executed locally |
| CPU release full scaling | Not executed locally |
| Native .morph fixture generation / evaluation | Not executed locally |
| Windows hosted CI headless | Check exact-head run in PR |
| Physical Windows Intel Arc presentation / GPU | Not measured |

No benchmark times, FPS, performance gain or hardware compatibility claims.
The Draft PR records current exact-head CI state, including pending/skipped
runs; require successful build, smoke, full benchmark rows and physical
measurements before making performance claims. Do not merge.
