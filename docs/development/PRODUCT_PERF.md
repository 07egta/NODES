# Product performance campaign (v1)

Refs #276, #171, #208, #210, #262. Starting main: f19b5ba7308be052fc06a8657c065667c6e0b027.
No changes to application, kernel, existing benchmarks, Cargo or save formats.
Existing engine-perf.yml remains independent.

## Scope and reproducibility

The Python stdlib-only developer collector orchestrates separate Rust release builds and
produces report.json (raw observations, SHA-256 fixtures and binaries, source SHA,
compiler, OS/CPU/RAM/GPU/driver where obtainable) and report.md. It is not a runtime dependency.
It reuses three existing examples and adds one independent example. See
[PERFORMANCE_PROTOCOL.md](PERFORMANCE_PROTOCOL.md) for existing invariants.

| Family | Fixed inputs | Measurements and checks |
|---|---|---|
| Graph | 10, 100, 1,000, 10,000, 16,384 nodes | Cold/warm evaluation and 50 slider edits; existing cache/result assertions |
| Data Tree | 128, 2,048, 12,288 singleton branches; existing rectangular matrix + empty branches | Flatten, graft, transpose, validation, unflatten; exact path and item values |
| NURBS / geometry | Existing analytic fixtures: 4–8,192 curve controls and 4–1,024 surface controls | Closest point, closure, surface area; independent oracles in geometry_numeric_benchmark |
| Intersection / Boolean | 1, 4, 16 independent pairs of non-coplanar overlapping or disjoint boxes | Boolean intersection/difference volumes; nonempty transverse edges, boundary residuals and empty disjoint result |
| Mesh | Existing 64², 256², 500² vertex grids and subdivision | Topology/boundaries, area, subdivision; known topology and analytic area |
| File I/O | Existing 2,000-node native project; STL/OBJ grids of 128, 2,048, 32,768 triangles | Native save/load/overwrite; STL/OBJ export and file read + parse; area, bounds, triangle count |
| Peak memory | Each benchmark process separately | Linux GNU time peak RSS; Windows GetProcessMemoryInfo observed peak working set; unavailable when not measurable |
| GUI | Optional isolated fresh profile per startup attempt | External process launch to existing rendered-frame screenshot marker, not input-ready time |
| UI | Existing --ui-profile JSON and optional PresentMon capture | CPU callback p50/p95/p99; displayed intervals only with a separate valid capture |

Large cases stay inside main's public limits (16,384 items/nodes, 250,000 vertices,
500,000 triangles). They are not 1M-point or 10M-triangle claims. Future limits and new
stress fixtures should be separately versioned. Boolean batch sizes increase operation
count, not face count. STL/OBJ and native project loads run after writes, not cold disk.
Intersection checks are sampled boundary checks, not complete topological proof.

## How to run

Use two clean distinct worktrees. Install the repository CI toolchain and Python 3.10+.
Use a fresh output folder **outside** both checkouts. In PowerShell from the candidate:

    python scripts/product_perf.py self-test
    python scripts/product_perf.py compare --base ../NODES-base --candidate . --output-dir ../perf-results-01 --warmups 2 --samples 30 --machine-class windows-laptop-igpu-16gb

Use the full historical baseline SHA, and keep the same fixtures to measure the roadmap's
10x goal; PR CI instead uses the current PR base against its actual merge commit.
On initial installation the new fixture is copied into the older baseline only for its
build; it is removed afterwards. Existing fixture sources must match exactly on both
sides. API drift or fixture changes fail closed rather than produce incomparable values.
Build targets are isolated and deleted after copying standalone executables; build logs,
binary hashes, raw stdout/stderr and reports are kept. No production code is copied.

Windows hosted CI is **headless**. Label a performance PR with the existing
`perf-regression` label to run both independent comparators. Manual workflow dispatch
requires a full baseline SHA. PR measurement uses the synthetic merge revision with
both parents verified; the base collector is used once this facility lands. Artifacts
and the job summary preserve failure information. This is opt-in, not a new mandatory
check for every PR. The old engine comparator is still useful for dev-profile,
small-latency evaluator changes.

## Windows physical laptop protocol

Target: Windows 11, 16 GB RAM, integrated GPU; record model, RAM, GPU/driver, Windows
build, power scheme, refresh rate, resolution, AC/battery, thermal state and other
running work. Metadata records the actual obtainable machine properties; the machine
class label is operator-declared and hosted CI does not qualify. Keep same driver,
power plan, display and settings, no unrelated foreground load. Keep build logs and
source SHA. Add `--gui` to the comparison only in an interactive desktop session.
The probe uses an isolated profile and polls the existing rendered screenshot marker
at 5 ms; it does not evict OS caches, include input-to-photon or prove input-ready.
Report these as warm-OS-cache launch trials. For true cold starts, reboot between
each launch, alternate revision across boots, record the procedure separately.
Record >=100 observations for interpretable p99; default 7 pairs is CI screening.

For a reproducible interactive scenario, load the same version-controlled .morph file,
same window size and camera, perform identical pan/zoom/rotate or slider actions
for a fixed 30 s active interval, close normally:

    ./NODES.exe --ui-profile new-profile.json
    python scripts/product_perf.py ui --profile new-profile.json --revision FULL_SHA --scenario "same model; 30s active orbit; 1200x720" --output ui-report.json --machine-class windows-laptop-igpu-16gb

Use the existing profile's event-bearing update distribution and distinguish its idle
intervals. The report preserves the original sampled/total/truncated counts.
CPU app-update wall time is **not presented FPS**. To evaluate 60 FPS, capture the
same active window with a pinned external PresentMon version supporting the legacy
`Application`, `ProcessID`, `MsBetweenDisplayChange` CSV schema; isolate one NODES.exe
process and one swapchain, capture only the declared active interval, retain version,
capture command and raw CSV. Pass `--present-csv capture.csv` to the ui command.
Only positive displayed intervals are summarized; excluded rows are reported,
not treated as frames. At least 100 displayed intervals required. A p95 interval
<= 1000/60 ms meets this explicit scenario's 60 FPS consistency target only;
not a blanket UI guarantee. Repeat identical scenarios on both versions; raw UI
reports remain separate, not gated on headless CI. If capture is unavailable, report
presented FPS as UNMEASURED.

## Statistics and gate

Warmup pairs are discarded from summary; measured pairs alternate AB/BA, executing
identical scenarios on the same machine sequentially. p50, p95, p99 use nearest rank
on one observation per process per case. For the geometry examples each observation
is the median of per-operation batch means; slider metrics are per-process summary
values (not pooled raw event latency). Mesh legacy text is rounded to 0.001 ms.
A regression requires both a median increase >= max(25%, 0.5 ms) and at least 70%
of pairs exceeding that threshold. One condition alone is INCONCLUSIVE (nonzero
exit; rerun before deciding); failed invariants, missing or nonfinite samples also
fail. No threshold applies to noisy tail percentiles or memory in this first version.
Peak memory is process-only, not GPU memory or whole-system utilization; Windows
polling can miss a final high-water mark and is labeled observed, not exact.
Each metric displays speedup and whether 10x relative to the selected baseline is
met; that is not necessarily the fixed roadmap baseline. Startup 1s is evaluated
only against p95 rendered-frame proxy if --gui ran. Physical target and true
presented FPS require interactive measurements. No Rhino/GH comparison.

## Validation and limitations

Source inspection against main and known PRs (#865, #972, #829, #974, #976, #937,
#978, #975, #973, #940). Existing production paths are untouched.
The development connector can save changes but the local environment has no
Cargo/rustc and cannot clone GitHub directly. Rust compilation, Clippy, fmt,
full workload execution, Windows physical startup/FPS/memory and comparison to
Rhino/GH are unverified pending actual checks. The synthetic collector self-test
is included in CI; synthetic values are never emitted as measured results.
