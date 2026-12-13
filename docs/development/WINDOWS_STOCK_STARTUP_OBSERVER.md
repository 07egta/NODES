# Windows stock-executable startup observer

**Base main SHA:** `b6e148016e1a7a6c5827b76f21647addb8bc2685`. **Target:** interactive Windows desktop only. No times have been measured by this PR.

## Scope and previous work

- [#1182](https://github.com/07egta/NODES/pull/1182) owns detailed stage receipts, detached-worktree instrumentation, first update and Ctrl+F screenshot response proxy, warm/cold aggregation. **Do not reimplement or merge its collector here.**
- [#1180](https://github.com/07egta/NODES/pull/1180) owns startup lazy category/recommendation optimization. No speculative optimization is included here.
- Existing `--startup-probe` checks nonuniform rendered screenshot; [#1690](https://github.com/07egta/NODES/pull/1690) audits GPU fallback. Neither is normal-startup input readiness.
- This PR adds an independent external observer for the unmodified release `NODES.exe`; no existing CI/renderer/init code changes. PowerShell/C# interop is measurement tooling only.

## Observability

| Metric | Definition | Limit |
| --- | --- | --- |
| process_start_ms | Parent stopwatch before Process.Start to method return | API overhead, not exact kernel process-creation timestamp |
| window_visible_ms | First 10ms polling observation of visible, PID-owned top-level HWND titled NODES | Not a presented frame, upper-biased by polling |
| first_presented_frame_ms | null | Requires actual presentation trace |
| input_ready_ms | null | Requires correlated input-to-response trace |
| 1-second goal | Process creation to genuinely usable displayed frame | Cannot pass from this observer alone |

Do not claim a 1-second startup from a visible HWND. The collector kills only its own child; focus/actual pixels are not proven. Use #1182 separately for an instrumented Ctrl+F/readback proxy and detailed phases.

## Reproduction on Windows

Build `cargo build --release --locked --bin NODES` for the target SHA. Run on an interactive Windows desktop, preferably unprivileged, with no unrelated NODES instances being timed.

```powershell
powershell -NoProfile -File scripts/measure-windows-startup-stock.ps1 -SelfTest -Exe target/release/NODES.exe -Output ignored
powershell -NoProfile -File scripts/measure-windows-startup-stock.ps1 -Exe target/release/NODES.exe -Output C:/perf/warm-main -Mode warm -Count 30 -SourceSha <HEAD_SHA>
```

Cold is an *operator-labelled restart-first* protocol, not automatically a cleared filesystem/GPU cache. Stage the target release binary and settings before restarting, do not prime it after restart, and run one sample per distinct restart (not Fast Startup shutdown):

```powershell
powershell -NoProfile -File scripts/measure-windows-startup-stock.ps1 -Exe target/release/NODES.exe -Output C:/perf/cold-01 -Mode cold -Count 1 -BootId reboot-01 -SourceSha <HEAD_SHA>
```

Repeat cold runs on distinct boots; document actual boot evidence separately. Record Windows build, CPU/GPU/driver, memory, disk, power/AC, antivirus, screen/DPI, build flags and environmental changes. Raw JSON contains each sample and executable SHA256. Fresh empty profile per attempt; current version does not accept populated fixture profiles. Warm samples are consecutive launches, no unmeasured primer. Any failures, timeouts and invalid data count in reliability statistics; compute p50/p95 only on genuinely observed valid samples, and explicitly report missing or failed samples. Do not silently drop first warm sample. To compare base vs head use the same machine, release profile, configuration, and sampling protocol.

## Verification limits

`-SelfTest` supplies chronology and false-success negative controls but needs a Windows host. Linux CI cannot execute a native interactive GUI benchmark; normal Check runs are code/build tests, not performance measurements. No process/frame/usable-startup elapsed time has been observed in this authoring environment. This task intentionally does **not** change initialization or renderer, and no speedup is claimed.
