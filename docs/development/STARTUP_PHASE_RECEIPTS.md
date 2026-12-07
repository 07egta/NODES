# Startup phase receipt protocol (measurement only)

## Scope / audit (2026-12-08 JST)

Baseline main: 1daf5712ac431d53aad5bdc8fa8db1e64cde10f5.
Goal: process creation to genuinely usable first frame <= 1,000 ms on a
physical Windows 11 laptop. **No current elapsed time or achieved speedup
is asserted.** This change adds only an external developer script and this
protocol. No tracked product source, initialization order, feature, dependency,
Cargo profile or existing workflow is modified.

- #179 closed/unmerged; main nevertheless contains the reconstructed single
  SettingsSnapshot read and conditional default demo creation (LIGHTSPEED_STARTUP.md).
- #241 merged: startup probe verifies a nonuniform screenshot, uses a compact
  window and may fall back to software mode in a separate process. It has no
  per-stage timestamps and is not input readiness evidence.
- #253 merged: mesh export settings I/O deferred; no measured startup gain.
- #469 merged: existing --ui-profile report destination guard. Its first update
  timestamps are CPU callback timings, not presented or input-ready frames.
- Open #870 owns Windows startup failures, recovery and package checks.
- Open #982 and #983 own cross-domain paired benchmark collectors and existing
  screenshot probe evidence; #1015 owns Windows desktop CPU/memory sessions.
  Their actual changed paths were inspected. This task does not edit those
  scripts or their product files, and does not require those PRs.
- NodeKind::all() is a static list (src/model.rs); no dynamic global node
  registration stage was found. WgpuVectorAccelerator opens its compute device
  lazily (src/compute_wgpu.rs), unlike the desktop Glow renderer.

## Observability contract

The script generates a temporary measurement-only Rust module and inserts
timestamp calls into a **new detached scratch worktree** of a full source SHA.
Every source anchor must occur exactly once. The normal product tree remains
unchanged. Build the scratch tree with the existing release profile. The
existing --ui-profile report includes raw measurement markers on graceful exit.

| Metric | Definition / limitation |
| --- | --- |
| process_creation_to_main_ms | Win32 GetProcessTimes creation timestamp to main entry via SystemTime, followed by Instant intervals; wall/monotonic drift checked. Includes loader/runtime before main; not a direct kernel CPU duration. |
| settings_snapshot_ms | exact SettingsSnapshot::load call; missing settings and disk read both included as actually executed |
| favorites_read_ms | separate existing load_favorites call; not all settings parsing/I/O |
| node_registration_ms | null: static registry, no runtime registration to time |
| node_categories_first_ms | first existing categories() call, when reached |
| node_list_first_ms | first existing ordered_kinds() call, when reached |
| glow_window_context_envelope_ms | before eframe::run_native to app creator entry; includes event loop, window and graphics context work; GPU-only time remains null |
| app_constructor_ms | app creator entry through NodesApp::new |
| first_update_end_ms | process creation through first app update callback completion; CPU-side only |
| input_action_ms | process creation until existing Ctrl+F shortcut sets find_open |
| input_update_end_ms | process creation until completed app update with find_open |
| input_readback_proxy_ms | process creation through nonuniform screenshot readback after the handled Ctrl+F and completed update |
| proxy_delta_to_1000_ms | proxy minus 1000; negative is below proxy target |
| presented_input_ready_ms | null: physical display/input-to-photon evidence unavailable |

The automated input is repeated at no more than 10 Hz, only while the
isolated process is foreground; polling interval 10 ms. This is an
upper-biased, observer-dependent readiness proxy, not the exact first
possible input frame, proof of a visible find dialog or physical display
presentation. The screenshot request and its readback also perturb timing.
Do not confuse its p95 with a stock application's physically presented
input-ready p95. Use a dedicated interactive Windows session; do not use
other applications or type while the tool is active. A failed focus, input,
readback, exit or clock check is not a successful sample.

GPU-only timing would require separate graphics-driver/ETW or eframe
instrumentation. Do not attribute the entire window/context envelope to
the GPU. The lazy compute backend should be measured separately on first
use rather than inventing a startup duration. Node list timings may be
null for a workspace that does not build the list; no missing stage is zero.
Spans can overlap; do not sum them.

## Windows reproducible procedure

Python 3.11+ standard library, Git, and the repository Rust toolchain are
developer-only dependencies. Python is used for Windows process supervision,
receipt aggregation and the scratch-source adapter; no new product runtime.
Run the script from the PR checkout, using an already fetched repository
and the same script version for both base and candidate. Example PowerShell:

    $script = "C:\src\NODES\scripts\startup_phase_receipts.py"
    $scratch = "C:\perf\nodes-startup-base"
    $sha = "1daf5712ac431d53aad5bdc8fa8db1e64cde10f5"
    python $script self-test
    python $script prepare --repo C:\src\NODES --sha $sha --worktree $scratch
    python $script build --manifest "$scratch\startup-measure-manifest.json"
    $exe = "$scratch\startup-measure-target\release\NODES.exe"
    $hardware = "Windows11; CPU/model; GPU/driver; RAM; SSD; AC/power plan; display/DPI; security software"
    python $script collect --mode warm --count 30 --exe $exe --manifest "$scratch\startup-measure-manifest.json" --output C:\perf\warm-base --hardware $hardware

For a clean profile omit --fixture. For a representative populated profile,
use a synthetic, non-sensitive settings fixture directory and supply the
same fixture to warm collection and the pre-reboot cold staging. No personal
recovery files. A warm collection runs an uncounted successful primer; each
measured process gets a fresh profile with identical initial contents.

Cold collection: prepare the profile before restarting (not shutdown with
Fast Startup). This avoids hashing/copying the executable or settings just
before the cold launch. Do not open NODES, read the executable or touch the
staged profile after reboot before collection. Windows startup prefetch,
antivirus and OS cache are not controllable here; "cold" means observed
restart-first protocol, not guaranteed empty disk/driver caches.

    python $script stage-cold --output C:\perf\cold-base-01
    # Restart Windows; run collection once after login.
    python $script collect --mode cold --count 1 --boot-id base-boot-01 --exe $exe --manifest "$scratch\startup-measure-manifest.json" --output C:\perf\cold-base-01 --hardware $hardware

Repeat staging/restarting for at least ten distinct boots and directories.
The script records uptime and estimates boot epoch; checks for a restart
after staging and duplicate boot epochs are safeguards, not proof of OS cache
state or an independently authenticated boot receipt. Do not run base and
candidate sequentially on the same cold boot. Alternate order across boots
and warm sessions. Preserve raw receipts, ui.json, build and machine
information. Do not mix different hardware, fixture hashes, build hashes or
instrumentation versions. Compare same settings, power, driver, display and
release configuration. Repeat if the clock or focus changes.

    python $script summarize C:\perf\warm-base C:\perf\cold-base-01 C:\perf\cold-base-02

Summary groups by source/instrumentation/binary/profile/machine/mode. It
reports nearest-rank p50/p95, counts and proxy delta. Fewer than 30 warm or
10 distinct cold samples, or any failure, is insufficient evidence for the
proxy goal. Physical presented-input goal remains unverified. For the actual
1 s acceptance gate, separately obtain a synchronized externally timestamped
input/display capture on the stock release binary (e.g. high-speed camera
with input trigger, or appropriately correlated input/presentation trace).
Measure the probe overhead with repeated stock versus instrumented runs,
report failures, and never equate a screenshot or an event callback with
a displayed frame. The external trace is not automated by this PR.

## Validation and handoff

Connector verified baseline sources and exact anchor uniqueness (12 anchors
in five files). Product source is not changed in this PR. Local Python is
available but the checkout cannot be cloned (DNS failure), Rust/Cargo are
unavailable, and this environment has no interactive Windows desktop.
The synthetic self-test, generated Rust compilation, stock/instrumented
comparison, native Windows collection, CI and timings are **not verified**.
No numeric receipt is supplied; the measured gap to 1,000 ms is unknown.

Run the self-test and compile the generated scratch source on Windows before
trusting the collector. Recheck anchors against a later main and coordinate
with #870 if startup signatures change. Check the actual PR head's CI, not
an older success. Keep draft and do not close or merge based on this document.
