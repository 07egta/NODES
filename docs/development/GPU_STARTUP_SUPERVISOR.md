# GPU startup supervisor acceptance (desktop Glow)

Initial pinned main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.
Follow-up baseline: `ce63f51c848f4d91eea199396165a292f2e11f2d`. This is independent of the GPU compute
adapter, renderer, and device-loss recovery. Production code is unchanged.
The fixture calls **NODES itself** with `--startup-check`; it does not implement
its own fallback loop.

## Source audit

- Ordinary launch selects Glow, hardware acceleration Preferred. An error
  returned by eframe is written to stderr and, if writable,
  `%LOCALAPPDATA%\NODES\startup-error.log`. A Windows GUI-subsystem executable
  may have no visible stderr. Ordinary launch does **not** automatically retry.
- `--software-rendering` requests hardware acceleration Off, not a guarantee
  of a CPU-only OpenGL driver or a DirectX/Vulkan backend.
- `--startup-check NEW_DIRECTORY` creates isolated profiles, first tries
  hardware preferred, then software requested only on failure. Each child
  has a 30-second watchdog. Success requires process exit 0 and the exact
  non-uniform screenshot frame marker, not just window creation. Both
  failures return exit 1 and write an actionable summary and diagnostic.
- Missing OpenGL libraries, driver crashes, unsupported GPU features and
  actual driver versions cannot be distinguished reliably by these markers.
  #870 owns native error dialog / panic logging; #1589 owns compute adapter
  capabilities; #1588 owns packaged offline per-mode probes. None is a
  dependency. This fixture specifically exercises the already merged #241
  supervisor; no edits to its implementation or existing CI files.

## Reproduction (Python 3.11+ development-only)

```powershell
cargo build --locked --bin NODES --bin nodes-cli
python scripts/gpu_startup_supervisor_fixture.py --self-test
python scripts/gpu_startup_supervisor_fixture.py --exe target/debug/NODES.exe --cli target/debug/nodes-cli.exe --output gpu-startup-evidence
```

On Linux a no-display negative control removes display environment variables
only in the isolated subprocess:
```sh
python3 scripts/gpu_startup_supervisor_fixture.py --exe target/debug/NODES --cli target/debug/nodes-cli --output gpu-startup-evidence --headless
```

The test requires the actual preferred/soft probe starts and no rendered
frame on the negative control. It rejects missing/contradictory summary,
wrong ordering, stale success evidence, and exit-code mismatch. The output
directory must be new; the host settings are not reset. Raw logs, isolated
profiles, process exit code and executable SHA-256 are retained. A CI pass
means the supervisor contract was observed, NOT necessarily GUI success;
read `gui_frame_verified` in receipt.json. The synthetic oracle self-tests
exercise only evidence interpretation, not NODES or a driver. Both CI platforms
also execute the actual nodes-cli CPU-only vector-add using two exact vectors;
check numerical results, exit status, backend, and absent adapter/fallback.
A GUI failure is not proof of absent compute hardware, and a CPU vector pass
certifies only that bounded CLI operation, not the entire CLI or CAD UI.
The Linux negative control separately launches the ordinary GUI in a fresh
profile and requires exit 1 with a preferred-mode error log. It does not
claim a visible dialog or simulate a physical driver failure.

## Windows 11 / Intel integrated GPU acceptance matrix

Use a disposable test profile on an interactive PC or VM. Use one identical
binary for all cases, with fresh output directories. Record the machine,
Windows version, GPU device name, driver version, build SHA and executable
hash. For example, use PowerShell:
```powershell
Get-CimInstance Win32_VideoController | Select-Object Name, DriverVersion, DriverDate, PNPDeviceID
```

| Case | Expected evidence | Status at authoring |
| --- | --- | --- |
| Current Intel integrated GPU driver | preferred may render; software must not be retried on preferred success | not run |
| Already available older OEM driver / low capability hardware | preferred failure triggers a separate software request; either rendered evidence or explicit both-mode failure | not run |
| Software-only/basic display or graphics-limited disposable VM | no false success; software request may also fail | not run |
| No display on Linux CI | both attempts started, no frame, exit 1 and parent error log | CI pending |
| Hosted Windows runner | record actual outcome, including a coherent explicit failure | CI pending |

Do not downgrade a working PC, disable its display device, edit driver
registries, or replace OpenGL DLLs just to force a failure. A Linux no-display
negative control is not an old Intel driver simulation. Windows hosted runners
do not certify physical Intel hardware. Record whether the normal interactive
launch actually shows a user-visible error separately (#870); do not treat a
log as a visible dialog. For an explicit software request even when preferred
passes, use a separate isolated profile and the existing
`--startup-probe NEW_REPORT_FILE --software-rendering` command; a frame is
only a startup/readback check. No GPU recovery, performance, or ordinary
automatic fallback claims.

## Follow-up evidence (2026-12-09)

Previous candidate `ca4556ea062872ec69a3bad792ebe70f12b43a6c`: [Check succeeded](https://github.com/07egta/NODES/actions/runs/48050927556), but [the dedicated workflow failed on both OSes](https://github.com/07egta/NODES/actions/runs/48050928088) before checkout: invalid checkout action SHA. No GUI/CLI fixture evidence was produced by that run. The follow-up uses the exact checkout action pin already present in current main's Check workflow, retains explicit candidate checkout, builds both binaries, and adds CPU CLI and ordinary no-display failure receipts. New candidate CI and physical Windows/Intel testing must be checked separately; old success is not transferable.
