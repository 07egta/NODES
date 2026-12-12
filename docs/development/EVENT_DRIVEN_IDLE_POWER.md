# Event-driven desktop idle power: verification protocol

Scope: #276 (partial; do not close). Baseline inspected: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`.
This change is confined to desktop wake scheduling, not graph evaluation,
geometry, GPU kernels, preview rasterization, or serialization.

## Static audit and policy

- The evaluator blocks on the latest-request mailbox and already requests an
  egui repaint after publishing a result. The UI additionally requested a
  repaint every 40 ms while stale; the animated status and diagnostics
  spinners also requested frames while busy. Replace this with a static
  busy message, one exact deadline for a pending submission (35 ms since
  last submission), and a wake on result publication or worker exit. The
  exit wake runs after the result sender is dropped, including on unwind.
- Schedule the pending submission after all edits, including late edits and
  document replacement; otherwise an edit at the end of a callback could
  wait indefinitely for another input event. Leave revision, cancellation,
  coalescing, and result-adoption decisions unchanged.
- A toast was redrawn every 200 ms even though its text is static. Wake once
  at its 4 s / 9 s expiry. A recovery error is now rendered in the same
  update that created the notification.
- Preserve the 20 s dirty-project recovery policy, including retry after a
  failed write; schedule the remaining time, not a fresh 20 s delay.
  Clean projects do not schedule this timer.
- Preserve explicit auto-rotation, hover-label deadlines, screenshot
  progress, input handling and framework animations. These are not
  unconditional idle refreshes. Existing viewport and graph snapshot cache
  semantics are unchanged. A dirty project is intentionally not completely
  quiescent because of recovery writes.

Related work: #1015 owns Windows session telemetry and large fixtures;
this PR does not modify its scripts, schema, workflow or fixture.
Historical Linux idle receipt:
`docs/development/GUI_IDLE_VALIDATION.json` (different SHA, 12 s,
quantized CPU time; not Windows or GPU evidence).

## Reproducible Windows laptop A/B

Use the same Intel Arc/iGPU (or other documented GPU), drivers, OS build,
display refresh rate, window size, scaling, power mode, AC/battery state,
battery charge range and room temperature. Disable unrelated background
work and keep the screen awake, brightness fixed, auto-rotation off, and
the same project and camera. Record both exact Git SHAs, executable
SHA-256, Rust version and build flags. Do not compare debug to release.
Use separate worktrees, build each with `cargo build --release --locked --bin NODES`.
Use the same small demo and a validated 10,000-node fixture (if #1015 is
available use its documented generator; otherwise identify the exact
fixture file by SHA-256). Repeat each scenario at least three times,
alternating baseline and candidate, and report individual runs and medians.

1. Start the GUI, open the saved project, wait for calculation and all
   notifications to settle for at least 15 s. Keep the app focused and
   pointer away from tooltips. Sample the next 60 s; repeat unfocused.
2. Separately sample 60 s immediately after an edit (dirty project),
   across recovery deadlines; test save/reload and recovery in a disposable
   project. Trigger a success notification and an error notification;
   ensure they vanish at 4 s and 9 s without another input. Test the
   diagnostics window open and closed.
3. During an expensive evaluation, stop moving the pointer. Verify that
   the latest result and diagnostics appear without any interaction.
   Rapidly edit, undo, replace the document and release the pointer;
   verify the final result without touching the GUI again. Check that the
   computation/reuse display does not change during settled idle.
4. Measure pan/zoom/selection and typing on a fixed sequence separately;
   confirm no missed input or delayed evaluation. Verify explicit
   auto-rotation still animates and screenshot mode still finishes.

Example of a 60-second CPU sample from a second PowerShell window,
with the already settled NODES PID supplied by the operator:

```powershell
$nodesPid = 1234  # replace with the measured instance PID
$p = Get-Process -Id $nodesPid
$started = $p.StartTime
$cpu0 = $p.TotalProcessorTime.TotalSeconds
$clock = [Diagnostics.Stopwatch]::StartNew()
Start-Sleep -Seconds 60
$p = Get-Process -Id $nodesPid
if ($p.StartTime -ne $started) { throw "Process identity changed" }
$elapsed = $clock.Elapsed.TotalSeconds
$corePercent = 100 * ($p.TotalProcessorTime.TotalSeconds - $cpu0) / $elapsed
[pscustomobject]@{
  Seconds = $elapsed
  CpuPercentOneCore = $corePercent
  CpuPercentAllLogical = $corePercent / [Environment]::ProcessorCount
  WorkingSetBytes = $p.WorkingSet64
}
```

For GPU use Windows Performance Monitor's GPU Engine utilization counter
with per-instance PID filtering (counter names can be localized), or an
ETW GPU trace. Capture each engine separately at 1 s intervals and report
its median/p95, not a sum of unrelated engine percentages. Task Manager is
a qualitative cross-check. Use a presentation trace (e.g. PresentMon if
the selected OpenGL backend is captured) to count presented frames within
the exact 60 s window. Report missing graphics counters as unavailable,
not zero. App callback counts are not presented frames.

Opt-in `NODES.exe --ui-profile new-report.json` provides existing
app-update totals, CPU callback p50/p95/p99 and event-bearing callback
durations. Close normally to write the report. This aggregates the whole
session including startup/shutdown; keep the session protocol fixed and
use a presentation trace for the exact idle interval. It does not measure
input-to-photon latency. Measure latency separately with a trace or a
high-speed camera and a repeated input sequence. If hardware supports
package/GPU energy counters, record joules and sampling duration; a battery
discharge or external meter run measures whole-system power, not NODES
alone. Do not infer watts from CPU/GPU percent.

## Results and gates

| Metric | Baseline | Candidate |
| --- | --- | --- |
| Clean idle app CPU % of one core / all logical CPUs | Not measured | Not measured |
| Clean idle GPU utilization by engine | Not measured | Not measured |
| Clean idle presents / 60 s | Not measured | Not measured |
| Dirty idle CPU / GPU and recovery writes | Not measured | Not measured |
| Input/event callback p50/p95/p99 | Not measured | Not measured |
| Input-to-photon latency | Not measured | Not measured |
| Whole-system power / energy | Not measured | Not measured |

Proposed acceptance: clean idle CPU below 1% of one logical core (record
normalized CPU too), no app-requested periodic wake in a settled clean
scene, no extra graph submissions after the final result, and no missed
input or increase beyond baseline variability in p95 response latency.
These are targets, not measurements. Dirty recovery and explicit animation
are separate scenarios. Any regression in recovery, latest-result adoption,
worker-disconnect reporting, or input blocks merge.

## CI and unit coverage

Existing `Check` workflow runs formatting, all-target check, strict Clippy,
all-target tests on Linux, then Windows tests/build. The PR-triggered
workflow validates the merge checkout (`GITHUB_SHA`); record its run URL,
head SHA and actual checkout SHA rather than equating them. Also inspect
the exact PR head with `git rev-parse HEAD` on a local checkout, then:

```text
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

Added regression coverage for settled idle, pending debounce boundary,
in-flight coalescing without a polling timer, notification expiry,
recovery deadline, and exit wake ordering on normal return/unwind.
The unit tests exercise policy/guard ordering, not real desktop scheduling,
hardware power, or presented FPS. Record actual CI status and exact SHA
in the PR; do not treat pending, skipped, cancelled, or an older green run
as evidence of a passing candidate.
