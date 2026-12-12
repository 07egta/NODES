# Windows desktop session performance protocol

Scope: physical Windows laptop CPU utilization and memory during settled idle and
active canvas gestures, using the actual desktop process and deterministic visual
fixtures. No product code, Cargo manifest, renderer or evaluation changes.

## Coordination and existing measurements

Main inspected at 7873f09f3c090fc8085627d0319a31f32060191e.
Refs #276, #171, #208, #33 (closed), #262, #210 (correctness prerequisites).
Do not close these issues. Existing main already has:
- `tests/engine_perf_tests.rs` and `scripts/compare_engine_perf.py`: paired
  evaluator regression gate (100/1,000/10,000 flow nodes; dev profile).
- `examples/coverage_perf.rs`: release graph, edit, Data Tree, mesh and native
  project I/O; correctness checks. See PERFORMANCE_PROTOCOL.md.
- `examples/mesh_topology_benchmark.rs`: up to 498,002 triangles, topology
  checks. `--startup-probe`: screenshot-verified startup marker, not input ready.
- `--ui-profile`: callback wall time, not presented FPS or input-to-photon.
- Open #982 and #983 already own paired cross-domain release benchmarks, startup,
  display-trace import and broad reporting. Their files and implementation are
  deliberately untouched; no dependency on either PR.

This increment adds a missing physical-desktop resource session, not a third
cross-domain benchmark. Use the existing main examples and CI for headless
timings. Do not compare historical dev numbers to release measurements.

## Status

No Windows laptop, graphical desktop, Rhino/GH or verified timing results in
this change. All goal cells remain unmeasured until evidence exists.

## Physical Windows campaign (Python 3.11+, Rust release build)

Use the same low-power laptop (e.g. 16–32 GiB, Intel integrated GPU), physical
display, Windows build, graphics driver, resolution/DPI/refresh rate, AC/battery,
power mode, and thermal starting conditions. Test AC and battery as separate
campaigns. Disable unrelated workloads, avoid Windows Update during a run, and
record ambient temperature, fan/thermal conditions, battery range, device CPU/GPU
model and RAM. Do not change security settings. Do not run other benchmarks
concurrently. A hosted Windows runner is not a physical laptop.

Use separate clean worktrees and target directories for base and candidate.
Retain `git rev-parse HEAD`, `git status --porcelain`, `rustc -Vv`,
`cargo -V`, Cargo.lock hash, build command/environment and binary SHA-256.
The collector's revision field is an operator assertion, not proof of a build.
Use the same release profile, Rust toolchain and feature flags for both.
Compile the program before any measurement.

~~~powershell
cargo build --release --locked --bin NODES
cargo run --release --locked --example desktop_perf_fixture -- C:\perf\fixtures
python scripts/windows_session_perf.py self-test
~~~

Use a single fixture set for both builds: canvas-100.morph, canvas-1000.morph,
canvas-10000.morph. The fixture generator uses native Graph and Project APIs,
a numeric chain with deterministic 20-column positioning, and round-trip
validation. Fixture generation and file opening are outside the session timer.
The collector copies the fixture into a unique output directory, checks the
node count, hashes the file, and starts an isolated profile. Do not save changes.
If the older revision lacks --ui-profile or cannot open the fixture, report
incompatible / unmeasured instead of substituting a different workload.

Example for one baseline run (substitute real full SHA and machine notes):

~~~powershell
$sha = git -C C:\perf\base rev-parse HEAD
python scripts/windows_session_perf.py collect --exe C:\perf\base\target\release\NODES.exe --fixture C:\perf\fixtures\canvas-1000.morph --nodes 1000 --scenario idle --role base --pair 1 --revision $sha --machine "laptop-A; CPU/GPU/RAM and driver" --power "AC; balanced; thermal protocol v1" --display "1920x1080; 100%; 60Hz" --build "release; same Rust version; locked" --duration 30 --output C:\perf\base-1000-idle-1
~~~

Wait until graph loading/evaluation is complete and then wait at least 20 seconds.
Press Enter in the terminal. A five-second lead-in allows returning focus to the
canvas before the sample period. Keep the canvas visible and do not minimize.
For an idle session, do not touch the mouse/keyboard. For pan-zoom, use the same
operator, layout and input device; move the canvas horizontally left/right by
approximately 300 screen pixels over two seconds each, repeat three times, then
alternate zoom-in/out one wheel notch per second around the canvas center for
the remaining time. Use a metronome/recorded input sequence if available; retain
the input trace or note deviations. Manual gesture variation is a confounder:
repeat a failed or inconclusive comparison under a controlled sequence and do
not interpret these figures as input-to-photon latency. Close the disposable
NODES window after the sampling-complete message, without saving. A failure,
early exit, missing UI report, changed fixture or AC/power scheme, or incomplete
counter series invalidates the sample. Record thermal/power changes not captured
by software manually and discard that pair.

For each of 100/1,000/10,000 nodes and idle/pan-zoom, perform at least five
pairs in interleaved order AB, BA, AB, BA, AB (A=baseline, B=candidate).
Use the same script revision and duration on both builds, different new output
directories, pair IDs starting at 1. Rest between sessions to return to the same
thermal state. A session's raw counter samples and UI JSON are retained.
Compare each scenario/scale separately:

~~~powershell
$base = 1..5 | ForEach-Object { "C:\perf\base-1000-idle-$_\session.json" }
$candidate = 1..5 | ForEach-Object { "C:\perf\candidate-1000-idle-$_\session.json" }
python scripts/windows_session_perf.py compare --base $base --candidate $candidate --output C:\perf\compare-1000-idle
~~~

## Metrics and regression rules

- CPU: delta of Windows GetProcessTimes (kernel+user) divided by actual elapsed
  time and logical processor count; 100% means all logical CPUs saturated.
  Idle goal <1% applies to this normalized, settled process average only.
- Working set: GetProcessMemoryInfo working set and observed lifetime peak
  working set (MiB), sampled once/second; the peak includes graph load and
  settling, and is a lower bound on the lifetime peak if a later peak occurs.
  PrivateUsage is private commit, not RSS/VRAM. Child processes, GPU memory,
  total machine RAM usage and power in watts are not included.
- UI JSON: existing CPU callback timings (including setup and closing) are
  preserved as diagnostic evidence. Do not convert callback timings or idle
  update intervals into displayed FPS.
- Recompute all resource metrics from raw counters. Fail closed on missing,
  nonfinite, unordered or inconsistent counters, power/fixture/environment
  mismatch, incomplete pairs or different AB/BA sequence.
- Provisional resource gate: median degradation > max(25%, absolute floor)
  and at least 80% of paired deltas exceed their own thresholds = REGRESSION;
  either condition alone = INCONCLUSIVE (nonzero exit); otherwise PASS.
  Absolute floors are 1 percentage point (CPU) and 32 MiB (memory).
  This is an engineering alert, not a statistical significance test.
- Outputs: session.json, ui-profile.json, fixture copy, isolated profile;
  comparison.json and comparison.md. Store with source/build/driver evidence.
  Avoid publishing personal paths or captured content from unrelated work.

## Independent main benchmarks and goal tracking

These commands use existing main, independently of #982/#983. Retain raw
outputs, exact source/toolchain and release profile; repeat at least five pairs
on matched hardware (alternate base/candidate, warm-up outside timing). Use
the existing regression gate for flow changes; never compare its dev-profile
figures to release data. Run one suite at a time.

~~~powershell
$env:NODES_SOURCE_SHA = git rev-parse HEAD
$env:NODES_RUSTC_VERSION = rustc --version
cargo run --release --locked --example coverage_perf > coverage.json
cargo run --release --locked --example mesh_topology_benchmark > mesh.txt
cargo test --release --locked --test engine_perf_tests -- --nocapture --test-threads=1
# existing dev-profile paired CI comparator (separate worktrees)
python scripts/compare_engine_perf.py --base C:\perf\base --candidate C:\perf\candidate --output engine-perf.json
~~~

| Goal / measure | Evidence and criterion | Status of this PR |
|---|---|---|
| Startup <= 1000 ms | Existing --startup-probe with external high-resolution timer to verified frame-rendered marker; cold after reboot and warm repeat separated. Not input-ready and not identical to normal startup. Retain log. | Unmeasured |
| Graph evaluation / recalculation | Existing coverage_perf cold/warm, 50 edits; engine_perf_tests partial and full edits, 100/1,000/10,000 nodes. p50/p95 by workload, keep raw timings; do not infer isolated node execution from graph elapsed. | Unmeasured |
| Major operations >= 10x | Pin a historical baseline SHA before optimization. Compute baseline p50 / candidate p50 only for identical inputs, correctness checks, build, hardware and operation boundary. 10x relative to NODES baseline is not 10x Rhino. | Unmeasured |
| Huge mesh | Existing mesh_topology_benchmark largest 498,002 triangles; coverage_perf includes validated subdivision. Million-triangle performance remains unmeasured by these fixtures. | Unmeasured |
| File I/O | Existing coverage_perf native save/load/replace includes validation; reads follow writes (not cold disk). Match file size/format and storage condition. | Unmeasured |
| CPU / RAM | Session collector and resource gate on 3 scales, idle/active. | Unmeasured |
| Presented 60 FPS | Record actual presented/displayed frame intervals with a display trace on physical Windows; report frame p50/p95/p99, frames >16.667 ms, dropped frames and capture tool/driver version. Use displayed frame interval <=16.667 ms at p95 as a provisional target for continuously active pan/zoom (not idle). | Unmeasured |
| Interaction response | Existing UI profile event-bearing callback timing; for actual input-to-photon latency use an external synchronized input/display measurement, not callback time. | Unmeasured |
| Rhino / Grasshopper | Same physical machine, version, equivalent workload/input/output/tolerance, comparable operation boundary, independent correctness and matched repetitions. No comparison if equivalence cannot be established. | Unmeasured |

Keep baseline SHA stable for long-term target progress. Preserve a separate
recent-main baseline for regression detection. Historical reports are immutable;
new sessions go into fresh directories. Do not replace missing measurements
with zero, an estimated speedup, or hosted-CI evidence labeled as laptop data.
This PR deliberately does not duplicate #982/#983's cross-domain paired release
runner, startup collector or display-trace importer. Those can complement this
protocol if integrated later; none is required to run the desktop collector.

## Validation

The contract workflow runs synthetic accounting/comparison tests on Linux and
Windows and a Win32 counter ABI smoke check on its own Python process.
Neither is a NODES performance result. The existing Check workflow checks the
Rust fixture example (all targets). Physical Windows sessions, real UI traces,
startup, energy and Rhino/GH are separate evidence; all remain unmeasured
until run. Do not mark the Draft verified until exact-head checks succeed.
