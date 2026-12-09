# Mixed native project memory lifecycle

One fresh process per fixture, one open/evaluate/close sequence. No production
changes or new dependencies. This is a **headless CPU/process memory proxy**, not
a native GUI/GPU measurement. The actual desktop worker retains its evaluator
across New; the benchmark follows that behavior by evaluating an empty graph
with the same evaluator after releasing the previous document and result.

## Fixtures and checks

| Scale | Nodes | Points | Exact circles | Generated spheres | Fixed grid meshes |
|---|---:|---:|---:|---:|---:|
| medium | 1,000 | 32 | 8 | 16 | 1 |
| large | 10,000 | 256 | 64 | 128 | 2 |

Remaining nodes are connected Number/Add pairs (with a final Number if needed).
Spheres use 64 segments and 32 rings; fixed mesh is a 64x64 vertex grid
(4,096 vertices, 7,938 triangles each). The generator uses the real bake,
validation, save and load APIs; generation is in a different process so it
does not inflate the measured process baseline. It asserts full round-trip
equivalence and enforces the existing 8 MiB native project file limit.
The measured process checks node names, preview flag, operation panel control,
group name/color/membership and note text/position, as well as every output,
including exact curve presence, sphere counts and fixed mesh equality.
These are supported persisted **node/canvas attributes**, not mesh vertex
colors, material or other unsupported v1 fields. Ordinary legacy .morph only.

## Reproduction

On the target Windows 16 GB machine, with other applications in a documented
normal state, record `git rev-parse HEAD`, `rustc -Vv`, Windows version,
processor and installed RAM. From the repository root in PowerShell:

```powershell
$env:NODES_MEMORY_SHA = (git rev-parse HEAD).Trim()
cargo test --locked --release --test mixed_project_memory -- --nocapture --test-threads=1
```

Dev-profile CI comparison:
`cargo test --locked --test mixed_project_memory -- --nocapture --test-threads=1`.
The ordinary Check workflow runs all targets; its default profile is not the
release profile. The dedicated `Mixed project memory (Windows)` workflow checks
out the PR head SHA itself, runs the release-profile benchmark on Windows,
records OS/CPU/RAM and publishes the raw log and a phase CSV. Hosted results
are still not physical-laptop validation. The child processes inherit stdout, so each MIXED_CONTEXT,
MIXED_CONTENT and MIXED_MEMORY line is preserved in the logs. Only a successful
child exit plus all expected phase records is a complete result.

## Phases and interpretation

- baseline: same process before load, evaluator initialized.
- loaded: immediately after real persistence::load, before evaluator or fixture
  checks; loading includes existing validation and baked-data validation.
- evaluated: real evaluator plus diagnostics finished; worker snapshot dropped,
  accepted document, outputs, report and evaluator still alive.
- closed_before_empty_evaluation: release the document, report and returned outputs;
  evaluator may still retain cache.
- closed_after_empty_evaluation: same evaluator processes empty graph (models
  desktop New), and empty result/report remain alive.
- closed_settled_1s: same process after a fixed one-second quiet period, without
  forcing allocator/OS trimming.

Windows resident bytes = WorkingSetSize, peak resident = PeakWorkingSetSize
(process lifetime), private commit = PrivateUsage (PROCESS_MEMORY_COUNTERS_EX).
Physical total and available from GlobalMemoryStatusEx at each phase. On Linux
resident and peak are /proc/self/status VmRSS and VmHWM; private commit is null;
physical RAM from /proc/meminfo may describe the host rather than a cgroup.
These are bytes, not allocator object counts; peak is not a per-phase peak;
working set includes shared pages and is not equivalent to private commit.
Do not infer a leak solely from nonzero post-close delta: allocator retention,
OS working set policy and process-global caches can keep memory committed.
No repeated opens, cache policy tuning, allocator trim, render or GPU counters.

For a practical 16 GB assessment, compare baseline, evaluated, lifetime peak,
and settled-close resident/private commit deltas; report physical available
memory at each phase, file size, node/vertex/triangle counts, OS/profile and
whether actual usable physical RAM is in the 16 GB class. As a provisional
screen only (not a product guarantee), private commit below 8 GiB and at least
2 GiB available physical RAM during evaluation leave some headroom; a larger
budget or low available memory warrants further inspection. Physical 16 GB
desktop testing must also include the real GUI, GPU shared memory and other
applications; hosted-runner RAM does not establish physical laptop usability.

## Results ledger

Baseline main: ce63f51c848f4d91eea199396165a292f2e11f2d.
No local Rust/Cargo/rustfmt or Windows host available, and direct clone failed
due to DNS. Source audit only at authoring; **no process-memory result yet**.
Use the PR's exact-head Actions run/logs for actual observations; don't copy
historical benchmark values. Linux numbers, if available, are not Windows
numbers. The workflow run associated with the PR head may test a merge
candidate instead of the exact head: record both SHAs if so.

Related PRs (actual changed paths inspected): #1015 desktop idle/pan-zoom session,
#1184 cache payload retention, #1722 memory-limit rejection, #1948 and #1561
soaks, #1831/#1825/#1823 document lifecycle fixes, #1674 UI resource lifetime,
#937/#1529 cache and evaluation scratch. This fixture does not depend on them
or edit their files. A path-filtered Windows evidence workflow is new; no shared CI, evaluator,
codec or GUI behavior changes.
