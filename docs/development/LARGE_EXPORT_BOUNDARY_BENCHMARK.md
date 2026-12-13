# Large prepared-mesh export boundary benchmark

Base main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.

## Scope

The desktop `StlExportUi::write` calls `stl_export::write_bodies_colored`
synchronously after preparing bodies. Measure that exact public call, including
format dispatch, validation, writing, flush/replace and split staging where
applicable. No codec, mesh preparation, print/Bambu output, UI, scheduler or
dependency changes. STEP/IGES/3DM and other distinct export boundaries are not
covered. Preparation, evaluation, file picker and settings persistence are
outside the timer.

Related PR changed paths inspected: #940 (STL/OBJ codec and dedicated I/O
benchmark), #1435 (PLY format fixture), #1174/#1479 (CAD GUI acceptance/capture),
#1689 (Windows release smoke), #1527 (runtime policy). No dependency on those
proposals. This benchmark concerns the shared prepared-mesh writer only.

## Reproduce

Windows first; Linux also supported. No new dependency. Only the benchmark
uses Windows process-memory counters or Linux procfs. Build once, then execute
each case in a separate process; never reuse the process peak across cases.

```powershell
cargo build --locked --release --example large_export_boundary_benchmark
$env:NODES_BENCH_SHA = git rev-parse HEAD
$bin = '.\target\release\examples\large_export_boundary_benchmark.exe'
foreach ($side in 224,448) {
  foreach ($format in 'stl','obj','ply') {
    foreach ($mode in 'combined','split') {
      foreach ($repeat in 1..3) {
        & $bin $format $side $mode
        if ($LASTEXITCODE -ne 0) { throw 'benchmark failed' }
      }
    }
  }
}
```

Linux: run the same executable without .exe, from target/release/examples.
For a quick check: `cargo test --locked --example large_export_boundary_benchmark`.
The path-filtered CI job builds the dev profile and runs the 36-case matrix on
each OS, checking out the PR head SHA explicitly. Do not compare its timings
directly to release runs. Each case uses two separate, deterministic open
planar grids, respectively 100,352 or 401,408 triangles in total; no solid or
manufacturing readiness claim. Smoke cases have 32 triangles. The two bodies
are identical across formats and modes; split and combined output bytes are
summed over all final files. Files live in a unique temp directory and are
removed after measurement.

## Metrics and interpretation

- elapsed_ms: wall time of the synchronous shared writer; fixture creation,
  process startup, output checks and deletion excluded. Includes OS filesystem
  behavior, so disk cache state, disk type, antivirus, hardware and load matter.
- rss_before_bytes/rss_after_bytes: process resident working set snapshots.
- process_peak_before_bytes/process_peak_after_bytes: native process high water
  (Windows PeakWorkingSetSize, Linux VmHWM). These include startup and fixture
  allocations. new_process_high_water_bytes is the increase in lifetime high
  water, not exact export-only allocation, heap use or system-wide memory.
- output_bytes: sum of actual final file sizes; expected face and file counts,
  no residual staging files, and binary STL's 84 + 50 * faces byte length are
  checked outside measurement. Not a format-conformance test.
- sync_ui_block_proxy_ms: identical to elapsed_ms by construction because the
  production UI invokes the function synchronously. elapsed_60hz_frame_intervals
  is the number of 16.67 ms intervals spanned, not measured dropped frames.
  No GUI is created and OS input delivery is not measured.

Use median and range across each group of three raw rows; keep failed/incomplete
matrices visible. Do not set a pass/fail speed threshold on shared CI runners.
Record CPU, RAM, OS, storage, build profile, commit and run URL for release
comparisons; a single run is not a demonstrated performance improvement.

## Windows GUI follow-up (not executed by this benchmark)

Use an actual project with comparable prepared mesh counts. Record desktop
build SHA and machine; arrange independent 60 Hz screen capture or
input-to-repaint recording. Trigger export after completing the file-picker
and overwrite confirmation. During the write, send a harmless canvas pan/zoom
or window interaction; record when it is first visibly handled and when
completion appears. Report no-response, queued input or accepted input
separately. Repeat with the project idle and each format; record the entire
UX time, which includes work excluded by the isolated timer. Never use the
proxy as evidence for this GUI test.

## Initial evidence state

Source inspection completed; the authoring environment has no Rust compiler or
repository network access for local cargo. No real measurements, compilation,
Windows GUI interaction or successful CI are claimed here. CI artifacts and
status must be attributed to the exact candidate SHA in the Draft PR.
