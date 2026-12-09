# OPEN SOURCE EVOLUTION Ω09 — UI performance and design

Base: `220d0c30b52ae1900881662f07766599eca42dcd`. Existing eframe/egui/Glow renderer and saved project schema are retained. This PR removes the full graph tutorial fingerprint scan when the tutorial is closed or complete, and adds opt-in UI timing. No dependency or renderer changes; no forced continuous redraw.

## Existing parallel UI work

At inspection: #239 wire drawing (CI running), #240 shared UI metrics (draft, Check success), #243 layout (Check failure), #244 bulk edits (failure), #245 themes/icons (Check success), #247 discovery (failure), #248 state (failure), #250 adaptive UI (failure). #229 changes the tutorial and command palette, and must preserve the lazy fingerprint behavior during integration. #240 and #245 overlap theme changes; do not blindly combine. #245's successful PR-head Check covered Linux fmt/check/strict Clippy/test/build and Windows test/build. Exact current-main candidate verification is required by the existing auto-merge workflow.

## Native measurement

Build both baseline and candidate with the same release profile, Windows/Intel Arc driver, screen resolution, scaling, and power mode. Start a fresh report path:

```powershell
cargo build --release --locked --bin NODES
.\target\release\NODES.exe --ui-profile ui-candidate.json
```

Open the same project, perform the same pan/zoom, node search, wire connection and inspector edit sequence, then close normally. The JSON is written at exit. Run idle and active scenarios separately and repeat three times. Reports contain only timing counters, not project contents, input text, cursor coordinates, or network activity. Each metric keeps the first 8192 samples and reports its total and whether it was truncated. Empty metrics have null percentiles. The process-entry times stop at first callback entry/end, not actual first visible frame. Callback time includes app UI work but excludes egui tessellation, GPU submission and display scanout; event-bearing update time is not input latency. Intervals include idle. Never label these values as GPU FPS or input-to-photon latency.

Use the existing release headless benchmark independently:

```text
cargo test --release --locked --bin NODES benchmark_canvas_pan -- --ignored --nocapture
```

For native presented FPS use PresentMon or an equivalent OS presentation trace during active interactions. Report CPU callback p50/p95/p99, actual presentation intervals, process working set and peak working set (Windows Task Manager or Get-Process), input-to-photon latency with external measurement, GPU adapter/driver and refresh rate. Targets: 16.67 ms at 60 FPS and 8.33 ms at 120 FPS for sustained active presentation, not idle repaint. Compare exact source SHA and record all raw evidence. No measurements were executed in this connector-only environment.

## Upstream evaluation / decisions

Graphite (Apache-2.0 reported by GitHub) is a candidate for interaction design and graph architecture study. egui-snarl and lyon reported NOASSERTION in GitHub metadata: inspect exact upstream license files and revisions before any copying. The provided egui_dock repository metadata was not resolved here; wgpu reported Apache-2.0. No upstream code copied; exact source/license audit remains necessary before any integration. Existing Glow renderer is deliberate: GPU migration must preserve startup on Intel Arc, and wgpu GPU benchmarks must be compared before a renderer switch. Study docking, search, wire path batching, keyboard focus and DPI independently rather than adopting a whole editor.

## Verification

Static source review only. Container has no cargo/rustc and direct GitHub clone DNS fails. Tests for bounded percentile data, disabled profiler and existing tutorial regression are present but unexecuted. No measured performance, native FPS, memory, input latency, or screenshot claim. Run fmt, clippy -D warnings, all-target tests, Windows build, native profile and actual DPI/keyboard checks before merging. Keep the existing merge-candidate validation; do not bypass CI.
