# 16 GB Windows laptop / Intel Arc GPU diagnostics

This independent developer example is a read-only receipt for the **current
main** GPU compute path. It does not change adapter selection, GPU rendering,
device-loss recovery, memory budgets, power measurements, startup behavior,
production shaders or dependency features. No GUI or startup integration.

Inspected base: `39a49a01740f62022fed8f6f38c7adec25cd4f83`.
Root Cargo uses wgpu 27.0.1 with std/gles/wgsl; the production
`src/compute_wgpu.rs` explicitly requests GL, uses default adapter selection,
requests downlevel limits and no optional features. GUI uses eframe/glow;
the wgpu capability report is not a measurement of that renderer.
Related drafts #1509, #1139, #885, #1099 and #1527 own other paths.
This tool does not use any unmerged code.

## Run from the repository checkout

Synthetic fixtures (no GPU):
```powershell
cargo test --locked --example laptop_gpu_diagnostics
cargo run --locked --example laptop_gpu_diagnostics -- --mock
```

Actual adapter probe, on the **physical target Windows laptop**:
```powershell
git status --short
$env:NODES_DIAGNOSTIC_SOURCE_SHA = (git rev-parse HEAD)
cargo build --locked --example laptop_gpu_diagnostics
if ($LASTEXITCODE -ne 0) { throw "diagnostic build failed" }
$exe = (Resolve-Path 'target/debug/examples/laptop_gpu_diagnostics.exe').Path
$out = Join-Path $env:TEMP 'nodes-laptop-gpu-report.json'
$err = Join-Path $env:TEMP 'nodes-laptop-gpu-report.stderr.txt'
$p = Start-Process -FilePath $exe -ArgumentList '--probe' -PassThru -NoNewWindow -RedirectStandardOutput $out -RedirectStandardError $err
if (-not $p.WaitForExit(30000)) {
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
    throw "Probe timed out; preserve stderr; no valid receipt"
}
if ($p.ExitCode -ne 0) { throw "Probe failed; inspect stderr" }
Get-Content -Raw $out | ConvertFrom-Json
Get-CimInstance Win32_ComputerSystem | Select-Object TotalPhysicalMemory
Get-CimInstance Win32_VideoController | Select-Object Name, DriverVersion, DriverDate, VideoProcessor
```

Run from a clean checkout; record the commit and whether Windows Update,
driver version or graphics preference changes between runs. On a hybrid
laptop, optionally run again with Windows Graphics Settings selecting the
other GPU for the diagnostic executable. Preserve each receipt separately;
do not assume OS inventory or a name hint identifies the selected adapter.
Do not share identifiers such as machine/user names; review driver output
before publishing. The declared source SHA is caller supplied for manual runs;
CI independently checks the actual checkout SHA. If the checkout is dirty,
do not describe it as an exact-commit receipt.

## Interpret the fields

| Field | Meaning / limitation |
|---|---|
| evidence | synthetic_mock never initializes a GPU; runtime_probe invokes wgpu on the current machine, possibly using a software adapter |
| enumerated_adapters | GL-only enumeration; may be empty/limited even when Windows sees a GPU |
| default_adapter_probe | separate headless selection with the same GL/default options as production; no surface |
| identity | backend-reported device class, vendor/device raw IDs, driver strings; empty driver strings are null; names are hints, not hardware attestation |
| available_features / downlevel_flags | adapter-advertised wgpu features and downlevel capabilities, not device-enabled features |
| adapter_limits / texture_format_capabilities | advertised compute and draw capability limits; not proof of desktop drawing or window presentation |
| production_requested_limits | the limits requested by the existing vector session; optional features are not requested; actual granted device limits are not exposed |
| production_limit_mismatches | all failed checks using wgpu's own limit comparison (including reversed minimum alignment rules) |
| adapter_vector_ceiling / production_requested_vector_ceiling | theoretical per-buffer and dispatch bounds for existing 64-wide padded-vector kernel, capped at 262144; zero means no admitted estimate; no claim of available RAM/VRAM |
| production_vector_smoke | separate real production accelerator attempt for one exact-known vector sum; backend and adapter receipt are kept together; successful CPU fallback is not GPU success |
| policy_cases | mock invokes existing conservative policy; exact CAD stays CPU and unmeasured Auto stays CPU |
| physical_intel_arc_confirmed / system_ram_measured | deliberately false in tool output; verify physical hardware and 16 GB using target machine and independent OS observations |

A synchronous driver call can hang despite the bounded future wait.
The supervised PowerShell command stops a stuck diagnostic process, not
the NODES application. No GPU is required to pass CI; a missing or software
adapter is not proof that the physical Arc target works. No benchmark,
render test, device-loss injection, memory allocation stress or power
measurement is included.

## Acceptance matrix

- Synthetic Intel integrated adapter with optional feature and driver strings;
  limited storage/dispatch capability; CPU adapter with no driver strings and
  no compute-shader flag.
- Check buffer, storage binding, dispatch and workgroup limits independently.
- Existing CPU forced, no accelerator, verified mock, invalid output, all six
  accelerator failure reasons and cancellation (no partial result).
- Existing routing: exact CAD CPU, unmeasured Auto CPU.
- CI checks out the **PR head SHA**, runs the fixture on Linux and Windows,
  produces a SHA-labelled synthetic JSON artifact; it does not run --probe.
- Physical Windows 16 GB + Intel Arc target: **not measured** by this PR.
  On target, save actual GPU receipt, OS RAM/driver observations, test the
  normal/alternate Windows GPU preference where present, and compare the
  existing vector smoke with its independent adapter receipt. No feature,
  speed, or hardware compatibility claim until this evidence exists.

Source API references: wgpu v27.0.1
[Instance](https://github.com/gfx-rs/wgpu/blob/v27.0.1/wgpu/src/api/instance.rs)
and [types](https://github.com/gfx-rs/wgpu/blob/v27.0.1/wgpu-types/src/lib.rs).
