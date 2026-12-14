# Idle CPU: empty and normal project, focused and background

Refs #276 (partial; do not close). Pinned main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.
Draft only. Do not merge.

## Narrow scope and coordination

- #1203 already owns event-driven evaluation completion, deadline-based toasts and recovery, and busy-spinner wakeups. Its app hunks were checked; none are copied or modified here.
- #1015 already owns broad Windows desktop CPU/memory telemetry, graph-size fixtures and paired performance gates. This experiment covers the missing focused/unfocused/minimized matrix only, uses the existing project CLI and a checked-in demo, and does not replace that collector or require its unmerged branch.
- #1527 owns laptop policy; #1204/#807/#1642 own command search/index/keyboard behavior. #1653 owns toast queue. #1590 owns document dirty state. Their changed paths/hunks were inspected as applicable. No renderer, evaluator, cache, persistence codec or general profiling changes.
- In main's `NodesApp::update`, `command_context()` runs even when the command palette is closed. A single selected node triggers `Graph::node`, a linear node lookup; the closed palette discards the snapshot. Build the snapshot lazily only when open; still call the normal closed `show()` to clear IME state. Modal and native-close behavior are unchanged. This is a source-level avoidable cost, not proof it dominates measured idle CPU. It does not change wake frequency.
- The other observed potential wakeups (stale evaluation 40 ms, busy spinner, toast 200 ms, recovery 20 s on dirty projects) remain #1203's responsibility. Explicit auto-rotation is intentional; do not change it as a side effect of this test.

## Physical Windows protocol

Use a physical laptop with an interactive desktop, not a hosted CI runner. Build both revisions with the same locked release configuration. Keep the screen on, resolution/refresh rate/DPI, power mode, AC or battery status, driver, thermal starting conditions, and application window size identical. Run AC and battery campaigns separately. Avoid unrelated work or updates during the measurement.

Example in PowerShell, in the candidate worktree:

```powershell
git rev-parse HEAD
git status --porcelain
rustc -Vv
cargo build --release --locked --bin NODES
Set-Content -Encoding ascii idle-empty.json '{"api_version":1,"edits":[]}'
python -c "import subprocess; subprocess.run([r'target\release\NODES.exe','--build-graph','idle-empty.json','idle-empty.morph'],check=True)"
python scripts/windows_idle_focus.py self-test
$sha = git rev-parse HEAD
python scripts/windows_idle_focus.py collect --exe target/release/NODES.exe --empty idle-empty.morph --normal examples/01.morph --revision $sha --machine "CPU/GPU/RAM, Windows and driver" --power "battery, balanced, temperature" --display "1920x1080, 100%, 60 Hz" --output idle-candidate-01
```

For the comparison use the same script revision and exact fixture bytes for both executables. Keep the build log, source SHA, Cargo.lock hash and executable SHA-256; the revision field in the report is an operator assertion. The script copies projects to a new output directory, checks zero/nonzero node counts, starts only its own disposable NODES process with isolated LOCALAPPDATA/APPDATA, and terminates only that process after sampling. The original project is never opened for editing.

For each launch, visually verify the exact file has opened (empty: zero nodes; normal: expected demo and geometry, not a fallback), dismiss first-run help if present, ensure no modal, no auto-rotation, no dirty edit, no active evaluation and no toast; for the normal demo select the last node once so the selection-dependent context lookup is exercised. Keep that selection throughout, without changing the document. The script cannot prove that evaluation has settled or that the expected scene is loaded; operator verification is required.

At each prompt, press Enter, then arrange the requested state in five seconds:
- foreground: NODES is the focused, non-minimized window, with pointer outside the canvas if possible;
- background: NODES is unfocused and non-minimized, preferably still visible in part (focus an inert window); the collector cannot prove pixel visibility or occlusion;
- minimized: NODES is minimized, another window is focused.

After the lead-in it requires 20 seconds of stable sampled window state and desktop input inactivity, then samples process kernel+user CPU every second for 30 seconds (defaults). Do not touch mouse/keyboard until the next prompt. State is verified at the sample boundaries, not continuously; GetLastInputInfo records only a timestamp, not input contents. A state mismatch, unexpected exit, changed desktop input, incomplete or irregular samples, changed project/executable bytes, or unknown state invalidates the report. An invalid report is not a pass.

Use at least five matched base/candidate pairs with alternating AB/BA and alternate `--reverse` for both members of every other pair (reverses fixture/state order). Restart each campaign under matched thermal conditions. Retain every raw report in a fresh directory; do not discard unfavorable complete samples. Report each of the six cells separately, with median and range across valid repetitions and paired deltas. This narrow script deliberately does not duplicate #1015's generic report comparator.

## Interpretation

CPU = difference of GetProcessTimes kernel+user (100 ns ticks) / monotonic wall time. Report both one-logical-core-equivalent % and normalized % of all reported logical CPUs. A 1% normalized idle target is provisional; one-core-equivalent 100% is one saturated logical core. A complete sample means evidence was collected, not that a CPU target was met. No GPU utilization, hardware watts, battery drain, displayed FPS or latency is inferred. OS/driver/other-process CPU and short state changes between samples are not covered.

| Project | Focused | Unfocused, not minimized | Minimized |
| --- | --- | --- | --- |
| Empty | Unmeasured | Unmeasured | Unmeasured |
| Normal (01.morph) | Unmeasured | Unmeasured | Unmeasured |

## Verification

The dedicated exact-head workflow tests CPU-accounting contracts on Linux and Windows, checks the Win32 ABI against the test's own Python process, and runs the two Rust palette regression tests on Linux. The existing Check workflow remains unchanged. These are correctness/smoke checks, not physical desktop CPU measurements. Local Rust toolchain and GitHub clone are unavailable; this submission cannot assert actual idle CPU improvement, watts, or a passing build until the appropriate evidence is available. Keep Draft.
