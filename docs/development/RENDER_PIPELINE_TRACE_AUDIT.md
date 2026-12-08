# Windows Glow pipeline creation audit — paired capture evidence

Pinned start main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.
**Draft only, no production optimization or performance claim.**

## Source audit

| Path | Finding |
| --- | --- |
| [startup.rs:166-194](https://github.com/07egta/NODES/blob/b6e148016e1a7a6c5827b76f21647addb8bc2685/src/startup.rs#L166-L194) | Native renderer is Glow/OpenGL. |
| [Cargo.lock](https://github.com/07egta/NODES/blob/b6e148016e1a7a6c5827b76f21647addb8bc2685/Cargo.lock) | eframe and egui_glow 0.33.3, glow 0.16.0; wgpu 27.0.1 for compute. |
| [egui_glow Painter](https://github.com/emilk/egui/blob/0.33.3/crates/egui_glow/src/painter.rs#L141-L255), [GL helpers](https://github.com/emilk/egui/blob/0.33.3/crates/egui_glow/src/misc_util.rs) | Constructor compiles vertex and fragment shaders and links one program; subsequent paints use the stored program. |
| [eframe Glow integration](https://github.com/emilk/egui/blob/0.33.3/crates/eframe/src/native/glow_integration.rs#L69-L70) | One Painter shared by viewports. |
| [viewport.rs:923-949](https://github.com/07egta/NODES/blob/b6e148016e1a7a6c5827b76f21647addb8bc2685/src/viewport.rs#L923-L949), [1298-1307](https://github.com/07egta/NODES/blob/b6e148016e1a7a6c5827b76f21647addb8bc2685/src/viewport.rs#L1298-L1307) | CPU projection cache miss rebuilds shapes/depth image; existing egui TextureHandle is updated. |
| [viewport.rs:1749-1795](https://github.com/07egta/NODES/blob/b6e148016e1a7a6c5827b76f21647addb8bc2685/src/viewport.rs#L1749-L1795) | Mode and scene generation participate in the projection cache key. Alternating modes can miss the single CPU projected cache without replacing GL programs. |
| [compute_wgpu.rs:31-67](https://github.com/07egta/NODES/blob/b6e148016e1a7a6c5827b76f21647addb8bc2685/src/compute_wgpu.rs#L31-L67) | One compute pipeline per successful GPU session; intentional retirement after error is outside the render-cache scope. |

Source-derived expectation for one successful Painter initialization: two
shader creations/compilations and one program creation/link, then zero from
ordinary paints of that same Painter. This is not a trace, a whole-process
count or driver-internal compilation evidence. GitHub code search returned
no hits even for known compute symbols; this targeted audit is not exhaustive.
No demonstrated redundant render pipeline was found, so adding a second
cache would be speculative. No shader, initialization, renderer, CPU raster,
graph or dependency changes are made.

## Coordination

At the final pre-submission search, #1792 had already opened on the same
main. It owns GL call parsing and per-frame receipts. Reuse its exact receipt
schema at [d1173be94fd519f62b42ce1ce46c4cc159a0fdd1](https://github.com/07egta/NODES/blob/d1173be94fd519f62b42ce1ce46c4cc159a0fdd1/scripts/audit_gl_pipeline_reuse.py).
The earlier parser draft in this branch is superseded: the final diff reads
JSON receipts rather than implementing a second GL parser. This independent
main-based complement requires #1792 (or its exact script in a separate
checkout) for capturing GL evidence. It adds separate untraced PresentMon
comparison, matched conditions and exact-head fixture CI. Neither PR is
authorized to merge.

Actual changed paths reviewed: #1195/#1522 (GL instancing/resident labs),
#1531 (occlusion lab), #885 (compute reuse), #1196/#866/#1198/#1090 (CPU
preview), #1672 (diagnostics), #1205/#983/#982/#1533 (general performance).
None of their files is changed. Do not duplicate their optimizations.

## Windows measurement protocol

The comparator is a developer-only Python standard-library tool, not a NODES
runtime dependency. No external tool is vendored. Python avoids a separate
product executable/build for reading the two capture formats.

1. Build baseline and candidate separately using
   `cargo build --release --locked --bin NODES`. Record Git SHA and executable.
   Same Windows version, actual adapter and driver, project hash, window
   resolution/DPI, power and VSync settings, CPU-only compute policy (exclude
   wgpu compute GL calls), and single window. Label software adapters as such.
2. Repeat each scenario (steady, alternating wireframe/solid, repeated
   parameter/geometry edits) with the same recorded input sequence and cadence.
   Warm up first; select 100–10000 complete presents and run several paired
   trials in alternating order. No idle pauses, resize or renderer restart.
3. Collect GL counts using [apitrace](https://github.com/apitrace/apitrace/blob/master/docs/USAGE.markdown)
   and the existing #1792 script. Inspect full unfiltered plain trace, confirm
   startup and one WGL context/window and select start/end swaps. Generate
   **untimed** JSON receipt for each build:
   
   ```text
   python scripts/audit_gl_pipeline_reuse.py nodes.txt --start-swap START_CALL --end-swap END_CALL --sha FULL_BUILD_SHA --scenario mode-switch > gl.json
   ```
   
   Use the #1792 script in its checkout if not on main. Do not pass
   `--frame-ms`; tracing perturbs timings. The comparator validates receipt
   frame counts, SHA, scenario, ordering, per-frame totals and rejects context
   creation in the measured window; it cannot independently authenticate the
   declared SHA, warmup count, context identity or shader source equality.
   Inspect original trace before proposing an optimization.
4. Collect timing in a **separate, untraced** run with the same operation
   sequence. Use [PresentMon console](https://github.com/GameTechDev/PresentMon/blob/main/README-ConsoleApplication.md)
   with `--process_name NODES.exe --v1_metrics --output_file present.csv`.
   Begin capture before launch; keep intended single process/swapchain.
   Use UTF-8 files; if PresentMon cannot observe GL presentation, record
   unavailable. MsBetweenPresents measures the CPU present-to-present
   interval, including event cadence, idle time, VSync and scheduling, not
   GPU render time or edit-to-visible latency. Do not substitute UI timings.
5. Create manifests for each pair with paths relative to each manifest
   (replace placeholders with observed values):
   
   ```json
   {
     "sha": "b6e148016e1a7a6c5827b76f21647addb8bc2685",
     "scenario": "mode-switch",
     "adapter": "actual adapter",
     "driver": "driver and OS version",
     "resolution": "window size and DPI",
     "settings": "project hash, VSync, power and compute policy",
     "application": "NODES.exe",
     "capture_protocol": "tool versions and recorded input cadence",
     "frames": 100,
     "trace_warmup": 30,
     "present_warmup": 30,
     "gl_receipt": "gl.json",
     "present_csv": "present.csv"
   }
   ```
   
   `python scripts/compare_render_pipeline_traces.py before.json after.json`
   outputs warm GL counts and signed deltas, median/p95 (nearest rank)/max
   CPU present intervals and counts above 60/30 Hz budgets. Warmup policy
   and sample counts must match. Incomplete, nonfinite, mixed-target and
   mismatched captures fail rather than being treated as zero. Compare all
   trials, not just the fastest. Do not upload raw captures of private projects.

## Verification and limitations

| Measurement | Baseline | Candidate |
| --- | --- | --- |
| Native warm GL call counts | Not captured | Not captured |
| Native p50/p95/max present interval | Not captured | Not captured |
| Intel Arc Windows hardware | Not run | Not run |
| Product rendering changes | None | None |

Local synthetic tests: 6 passed (SHA/scenario/total/order corruption, context
recreation, traced-timing rejection, percentile and budget math, missing or
mixed PresentMon rows, paired comparison). Injected link call 1 vs 0 and
p95 10 vs 10 ms validate arithmetic only, not NODES performance. Local
Rust/Windows/GPU execution and git clone are unavailable. Dedicated Windows
and Linux CI verifies exact PR head and runs synthetic tests, not native
graphics. Record current CI state in PR.

Next: an A/A stock capture on Intel Arc to validate the measurement path.
Only optimize an existing resource owner if redundant creation of the same
configuration is actually observed. If warm counts are zero, investigate
CPU projection/raster/texture transfer separately with existing CPU preview
benchmarks and their owning PRs. Preserve screenshot/picking parity in any
future production patch.
