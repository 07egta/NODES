# Stock CPU preview: paired regression receipts

Scope: the existing release `benchmark_stock_preview_latency` in
`src/stock_preview_bench_tests.rs`. No product code, existing benchmark,
dependencies, or shared CI changed. No dependency on another PR.

## Reproduce on one machine

Python 3.11+, Git and the repository's supported Rust toolchain are required.
Use two clean, separate detached checkouts of the full SHAs, and run the
candidate-side script from outside both checkouts. Use an unused output
directory outside both checkouts.

```text
python candidate/scripts/compare_stock_preview.py --self-test
python candidate/scripts/compare_stock_preview.py --base baseline --base-sha BASE_FULL_SHA --candidate candidate --candidate-sha CANDIDATE_FULL_SHA --output stock-receipts
```

The baseline and candidate must have identical benchmark source and stock
01/02/05.morph file bytes. If the harness or input changes, establish a new
baseline rather than claiming an apples-to-apples speedup. Both builds use
separate temporary targets, locked release dependencies, and the same compiler.
The executable is selected from Cargo's compiler-artifact JSON and hashed.
The runner checks the exact SHA and clean tree before and after the campaign.
The existing benchmark performs a warm edit and eight alternating timed edits
per stock project. The wrapper discards one complete outer run per revision,
then records seven pairs of fresh processes in alternating order. It stores
build/run logs, raw cycle values, medians of per-run medians, fixture and binary
hashes, toolchain, platform and selected build/runner environment. CPU model may
be unknown; the metadata does not prove identical thermal or power conditions.
Correctness flags, baseline/edited parameters and output counts must agree;
this does not establish full geometric or raster equivalence.

The default is advisory, suitable for noisy shared CI: regression requires
a median increase of at least max(25%, 0.5 ms) and at least five of seven
paired increases exceeding the same floor. Relative median absolute deviation
above 15% on either side, zero median, or contradictory evidence produces
inconclusive. These are provisional screening rules, not statistical confidence
bounds. On a dedicated machine, add `--gate` to return 1 for regression and 2
for inconclusive. Invalid or missing evidence is always nonzero (2). A clean
result means no regression detected for this workload, not general performance
certification. Retain the entire output directory; never report partial logs
as a completed comparison. Do not enable NODES_PREVIEW_PHASES or
NODES_PREVIEW_DIGEST for timing runs.

## Coverage boundaries and prior work

| Domain | Existing main measurement | Scope of this increment |
|---|---|---|
| Startup | src/startup.rs, src/ui_profile.rs | Not measured; native launch / first input-ready frame require separate evidence. |
| Evaluation | scripts/compare_engine_perf.py, examples/coverage_perf.rs | Stock edit evaluation time, complementary to existing engine gate. |
| Geometry | examples/geometry_numeric_benchmark.rs, examples/mesh_topology_benchmark.rs | Stock preview includes geometry evaluation but does not isolate kernel operations. |
| Memory | examples/feather_memory_benchmark.rs (workload for external process-memory tools) | Not measured; no invented RSS. |
| UI response | src/canvas_perf.rs, src/stock_preview_bench_tests.rs, src/ui_profile.rs | Completed headless CPU preview frame and evaluation+frame proxy; no OS input-to-photon, GPU, or presented FPS claims. |

At pinned main b6e148016e1a7a6c5827b76f21647addb8bc2685, open PRs
#982, #983, #1205 and #1533 already cover broad cross-domain performance
comparison; #1015 and #1182 cover real desktop resource and startup protocols.
#1194 and #1200 change canvas benchmarks; this increment deliberately leaves
them alone. Do not copy their runners, alter their files or require their merge.
The stock preview comparison is independently usable on current main.
The dedicated contract CI runs only synthetic parser/classifier checks on
Linux and Windows at the exact PR head. Shared CI is not real laptop evidence.
No startup, memory, GPU, physical Windows or performance values have been
measured by this increment.
