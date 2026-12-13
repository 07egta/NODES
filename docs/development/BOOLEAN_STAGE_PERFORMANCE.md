# Native B-rep Boolean stage performance fixture

Baseline inspected: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5` (main, 2026-12-07 UTC). No product algorithms, Cargo dependencies, existing tests or workflows changed. This is not a measured performance report yet.

## Static audit and hypotheses

| Priority (provisional) | Stage | Source and reason |
| --- | --- | --- |
| 1 | Candidate enumeration | `vendor/truck-shapeops/src/transversal/loops_store/mod.rs:572-611`: every face pair is enumerated; `vendor/truck-meshalgo/src/analyzers/collision.rs:164-259` already uses triangle bounds and sweep candidates. Face BVH work belongs to #986; dense overlap still needs work. |
| 2 | Tessellation/retry/validation | `crates/sc-kernel/src/ops.rs:1176-1326,1882-1913`: operand meshing, possible refined remeshing, candidate tessellation/membership checks, copies and retries; `integrate/mod.rs:86-98` meshes or copies operands. May dominate curved or difficult cases. |
| 3 | Surface intersection | `transversal/intersection_curve/mod.rs:27-73,157-181`: triangle interference -> polyline graph -> double projection with up to 100 iterations per point. |
| 4 | Trim/split and face classification | `transversal/divide_face/mod.rs:20-95,158-253` projects boundaries to UV with fallback searches; `faces_classification/mod.rs:32-70` and `integrate/mod.rs:72-85,99-126` resolve components and ray crossings of unknown faces. |
| 5 | Repair and provenance | `crates/sc-kernel/src/boolean_record.rs:110-147` heals, samples every output edge 33 times and carries history; `heal.rs:539-649` reconstructs shells. |

These are source-based priorities, NOT timings. Reorder by measured stage contribution separately for Union, Difference (Cut), Intersection (Intersect), geometry type and outcome. Existing #982 is broader end-to-end performance; #747 concerns certified disjoint boxes; #986 changes face-pair selection. This fixture is independent of all three. The existing kernel profile counts Boolean as a single outermost timed span, including nested tessellation.

## Reproduce (Linux)

```sh
python3 scripts/boolean_stage_perf.py --self-test
cargo build --locked --release -p solidcraft-kernel --example boolean_stage_fixture
python3 scripts/boolean_stage_perf.py --binary target/release/examples/boolean_stage_fixture --samples 10 --cases overlap apart touch thin translated contained sphere_lens crossed_cylinders compound8 compound32
```

Run profiling in a separate target directory to preserve normal release timing:

```sh
CARGO_TARGET_DIR=target/boolean-profile CARGO_PROFILE_RELEASE_DEBUG=2 CARGO_PROFILE_RELEASE_STRIP=none CARGO_PROFILE_RELEASE_LTO=off RUSTFLAGS="-C force-frame-pointers=yes" cargo build --locked --release -p solidcraft-kernel --example boolean_stage_fixture
python3 scripts/boolean_stage_perf.py --binary target/boolean-profile/release/examples/boolean_stage_fixture --output boolean-profile-results --samples 3 --profile-repeat 5 --cases crossed_cylinders compound8 --perf --dhat
```

Requires Linux perf permissions and Valgrind DHAT for optional stage profiles, plus GNU time for process RSS. Increase timeout only explicitly for expensive cases. Repeat with --mode reuse and --threads 2/4 separately. Rebuild from a fixed clean checkout and record CPU model, physical machine, compiler, power mode, flags and target SHA; do not compare different profile builds as speedups.

## What the metrics do and do not mean

- Wall time and existing kernel timer cover only the production native Boolean call (including diagnostic capture), not construction or independent oracle checks. Fresh processes avoid between-sample retained caches; reuse is explicitly separate. Input shape construction and oracle measurement are included in process RSS, NOT timed operation wall time.
- Process RSS is peak KiB per process, not heap or per-stage peak. Perf uses CPU-clock call-stack sampling; period_ns is sampled CPU time, not disjoint elapsed wall time. Classify youngest matching stack frame with operation marker, and retain Boolean other and outside/unattributed. Inlined/unwound frames and worker stacks lacking the marker may be unattributed. A missing stage is not a measured zero. Candidate enumeration and intersection may be inseparable where inlined/mixed.
- DHAT attributes cumulative allocations and bytes live at the **global** heap peak to allocation stacks, not the peak simultaneous memory of each individual phase. It is a separate instrumented run, not a speed benchmark. No claim of exact per-stage wall time or peak RSS. A full exclusive per-stage wall/peak instrumentation pass would require separate measurement hooks or a scratch-only instrumented checkout.
- Record raw JSON, profiler data, diagnostics, rejected reasons (not a complete count of all retries), input/output topology counts. Never combine instrumented and normal timing. If profiling denied or stack marker absent, report missing rather than zero.
- Each case has an independent analytic volume oracle (boxes including thin overlap and translation, sphere lens, perpendicular cylinders and separated compounds). For nonempty results require finite measured volume in the stated tolerance and closed native shells. Empty is successful only when the oracle expects exactly zero and diagnostics do not flag approximation/unverified. This is a necessary sampled/topological check, not a certified full set-equivalence test. Curved volume tolerance is 0.5% of one operand volume; thin box tolerance is absolute, not scaled to large operands. Distinguish verified-by-fixture nonempty/empty, approximate, unverified, oracle failure, kernel error, and not observed (including timeout/process failure). Success fraction uses planned samples. Report successful and failed wall distributions independently; do not call a faster failure an improvement.
- Candidate-stage heap numbers and CPU samples are estimates and must not be reported as exact stage wall time/memory. Prioritize by actual profile and outcome-specific p50/p95 only after enough valid runs.

Validation at submission: source audit only; Rust compile and profiler execution not available locally. No timings, memory values, success rates or performance multipliers are asserted. Draft until fixture executes and profiling is validated.
