# Windows Glow pipeline creation audit (2026-12-08)

## Scope and static findings

Pinned start main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.
No rendering, shader, GPU initialization, dependency, graph or persistence change.
The repository's code-search endpoint returned no matches even for known compute
symbols, so this is a targeted source-path audit, not a proof about every file
or driver.

| Path | Finding |
| --- | --- |
| [startup.rs:166-194](https://github.com/07egta/NODES/blob/b6e148016e1a7a6c5827b76f21647addb8bc2685/src/startup.rs#L166-L194) | Native renderer is Glow. |
| [Cargo.lock](https://github.com/07egta/NODES/blob/b6e148016e1a7a6c5827b76f21647addb8bc2685/Cargo.lock) | eframe/egui_glow 0.33.3, glow 0.16.0; wgpu 27.0.1 for separate compute. |
| [egui_glow Painter](https://github.com/emilk/egui/blob/0.33.3/crates/egui_glow/src/painter.rs#L141-L255), [GL helpers](https://github.com/emilk/egui/blob/0.33.3/crates/egui_glow/src/misc_util.rs) | Constructor compiles vertex and fragment shaders and links one GL program; the program is a stored field, used by subsequent paint calls. |
| [eframe Glow integration](https://github.com/emilk/egui/blob/0.33.3/crates/eframe/src/native/glow_integration.rs#L69-L70) | One Painter shared across viewports; paint calls reuse it. |
| [viewport.rs:923-949](https://github.com/07egta/NODES/blob/b6e148016e1a7a6c5827b76f21647addb8bc2685/src/viewport.rs#L923-L949), [1298-1307](https://github.com/07egta/NODES/blob/b6e148016e1a7a6c5827b76f21647addb8bc2685/src/viewport.rs#L1298-L1307) | CPU projection cache miss rebuilds projected shapes/software depth image; an existing egui TextureHandle is updated, not replaced by a new shader. |
| [viewport.rs:1749-1795](https://github.com/07egta/NODES/blob/b6e148016e1a7a6c5827b76f21647addb8bc2685/src/viewport.rs#L1749-L1795) | Mode and generation are projection cache inputs; depth raster is CPU. Alternating modes can miss the single projected cache without changing GL programs. |
| [compute_wgpu.rs:31-67](https://github.com/07egta/NODES/blob/b6e148016e1a7a6c5827b76f21647addb8bc2685/src/compute_wgpu.rs#L31-L67) | One compute pipeline per successful session; intentional retirement on failed operation is not a rendering cache miss. |

Source-derived expectation for one successful Painter initialization: 2
shader creations/compilations and 1 program creation/link, followed by zero
such calls from the same Painter during ordinary painting. Not an observed
trace, not a count for the entire process or the graphics driver. No evidence
of repeated identical production render-pipeline creation on this path, so
adding another cache would be speculative. In particular, do not change GPU
initialization, retire semantics or shader quality to make a counter smaller.

Coordination: #1195 and #1522 own separate GL instancing/resident experiments;
#1531 owns the occlusion lab; #885 owns wgpu compute reuse; #1196, #866, #1198,
#1090 own CPU preview work; #1672 owns read-only diagnostics. Checked their
actual changed-file lists. #1205/#983/#982/#1533 own broader benchmark gates.
No dependency on unmerged work. None of those paths are changed here.

## Collect paired Windows captures

This developer-only Python standard-library tool is a small external capture
adapter, not product runtime code. A Rust implementation would require another
executable/build to read two text formats; no product Python or GPU dependency
is added. External tracing tools are not vendored or required by NODES.

1. Build the pinned baseline and candidate separately with `cargo build --release --locked --bin nodes`
   (verify binary name in Cargo.toml), record exact Git SHA and exe path.
   Use the same Windows version, actual GPU adapter, driver, resolution/DPI,
   power mode, project, CPU-only compute policy (avoid wgpu GL compute in this
   trace), one window and same display settings. Record VSync and capture tool
   versions. If the renderer is software, label it software.
2. For each scenario (steady, alternating wireframe/solid, repeated edit of
   the same geometry parameter), use an identical recorded input sequence and
   cadence. Warm up first; collect at least 100 presents, preferably several
   paired trials in alternating order. Ensure no idle pause, resize, renderer
   restart, other window, context recreation or project change except the
   defined edits. Record any deviations. The present interval includes input
   cadence, idle/event-driven behavior, vsync and CPU scheduling; it does not
   isolate GPU execution or edit-to-visible latency.
3. For API counts, launch the process from the beginning under
   [apitrace](https://github.com/apitrace/apitrace/blob/master/docs/USAGE.markdown):
   `apitrace trace --api gl path-to-nodes.exe`, then export the complete plain
   trace with `apitrace dump application.trace > trace.txt` (cmd.exe or UTF-8
   output, no ANSI colors or thread-ID decoration). Inspect that the trace
   contains numbered glCreateShader/glLinkProgram and WGL SwapBuffers lines,
   one swap target, and no capture loss. Select the number of warmup swaps.
   The analyzer counts calls, not successful objects or internal driver
   compilation; it cannot prove shader source equality or distinguish GL
   contexts that happen to share a swap target. Inspect unexpected calls and
   their shader source/context before proposing a cache.
4. For timing, run the same sequence in a **separate, untraced** launch. Use
   [PresentMon console](https://github.com/GameTechDev/PresentMon/blob/main/README-ConsoleApplication.md)
   with `--process_name <actual-exe-basename> --v1_metrics --output_file present.csv`.
   Begin capture before launch and stop after the measured sequence. Keep
   exactly the intended process/swapchain. If PresentMon cannot observe this
   GL presentation path, record unavailable rather than substituting UI
   callback duration. MsBetweenPresents is present-to-present CPU interval,
   not GPU render duration or displayed frame latency.
5. For each pair, supply two JSON manifests (paths relative to each manifest):
   
   ```json
   {
     "sha": "b6e148016e1a7a6c5827b76f21647addb8bc2685",
     "scenario": "mode-switch",
     "adapter": "replace with observed adapter",
     "driver": "replace with driver and OS version",
     "resolution": "replace with window size and DPI",
     "settings": "replace with project hash, VSync, power and compute policy",
     "capture_protocol": "replace with tool versions and recorded input cadence",
     "frames": 100,
     "trace_warmup": 30,
     "present_warmup": 30,
     "trace": "trace.txt",
     "present_csv": "present.csv"
   }
   ```
   
   `python scripts/compare_render_pipeline_traces.py before.json after.json`
   emits per-API startup/warm counts, p50/p95 (nearest rank)/maximum CPU
   present intervals, samples above 60/30 Hz frame budgets and signed deltas.
   Warmup and measurement windows must match between builds; select the
   matching phase in each separate capture. Reject missing startup evidence,
   insufficient samples, mismatched metadata, nonpositive/nonfinite timing
   and mixed targets. Compare all paired trials; do not report the fastest
   trial alone. Use untraced screenshots and geometry/picking checks for
   quality equivalence if a later production patch is warranted.

## Evidence, limitations and next action

| Metric | Baseline | Candidate |
| --- | --- | --- |
| Warm GL creation/link calls | Not captured | Not captured |
| p50/p95/max present interval | Not captured | Not captured |
| Intel Arc Windows hardware | Not run | Not run |
| Product rendering changes | None | None |

Local synthetic analyzer fixtures: 6 passed, including an injected additional
warm link (1 versus 0), warmup/end boundaries, p95/threshold math, missing
startup/short trace, mixed targets, invalid/nonfinite intervals and mismatched
capture conditions. These numbers test the analyzer only and are not NODES
performance. Local native Rust/Windows/GPU execution and direct Git clone
are unavailable. The dedicated CI tests the same analyzer fixtures, not a real
GPU. Check workflow and exact-head fixture workflow results are recorded in
the Draft PR when available.

Next: perform an A/A stock capture first to validate the tool and the expected
steady count on real Intel Arc hardware; then identify a demonstrably redundant
GL creation call before touching a cache. If warm counts are zero, investigate
CPU projection/raster/texture upload separately using the existing stock CPU
preview benchmarks, coordinating with the existing PRs instead of duplicating
their implementations.
