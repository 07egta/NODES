# Serial graph depth and stack-budget evidence

Draft only; do not merge. Starting main: `ce63f51c848f4d91eea199396165a292f2e11f2d` (2026-12-09 JST).

## Scope and prior evidence

- The existing main `tests/large_graph_tests.rs` already checks a 10,000-node scalar chain, including cold computation; `tests/engine_perf_tests.rs` has 2,000-node and 100/1,000/10,000-node timing cases. This example is a separate **stack-budget and depth-capacity** measurement, not another implementation of evaluation or cache/branch benchmarks.
- Existing Draft [#1181](https://github.com/07egta/NODES/pull/1181) owns evaluator phase/chain/group measurements (100/1,000/10,000, warm/edit and instrumentation). Its [exact-head measurement workflow](https://github.com/07egta/NODES/actions/runs/47937809352) succeeded at `d92e8c90dc8583bcb4db710a312813b3d2ce1065`. Do not copy that implementation or treat its measurements as this revision.
- #1183 covers disjoint/compensating edits; #934 dependency indices, #976 scheduler, #838 demand planning, #937 cache, #1130/#1165 tagged port evaluation. No production code, algorithms, dependencies or existing workflow changes.
- The fixed main's `Graph::topological_nodes` (src/model.rs) uses an iterative Kahn queue and indexed edges, and `levels` / `Evaluator::evaluate` (src/engine.rs) iterate levels. The desktop worker (src/app.rs) is created with a normal thread Builder (no explicit stack size). These are source observations, **not** measurements of stack bytes or a proof about every node.

Historical Linux dev-profile Check [47937809359, job 147043018223](https://github.com/07egta/NODES/actions/runs/47937809359/job/147043018223), tested the merge candidate `898c972` for #1181 into old main `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`. Its logged cold times:

| Nodes | Cold ms | Fixture |
| ---: | ---: | --- |
| 100 | 0.430 | Number / Multiply / Add chain (flow) |
| 1,000 | 4.381 | Same flow |
| 2,000 | 15.881 | Number / Add chain |
| 10,000 | 49.680 | Same flow as 100 and 1,000 |
 
The 10,000-node scalar capacity test also passed in that historical Check. These values are not a comparable single matrix (different graphs) and not timings of this new example. No historical stack budget was recorded. No speedup or tested maximum for the new head is claimed.

## Reproduce

From this PR's checkout, with the repository-pinned toolchain and a quiet machine:

    git rev-parse HEAD
    rustc --version --verbose
    cargo --version
    cargo run --locked --example serial_depth_benchmark -- --matrix
    cargo run --release --locked --example serial_depth_benchmark -- --matrix

For one isolated case:

    cargo run --locked --example serial_depth_benchmark -- --case 10000 1024

A separate exact-head workflow, Serial depth evidence, runs the dev matrix on Windows and Linux. It records source SHA, compiler, host/CPU, requested stack, raw output and per-condition summaries, and preserves logs when a case fails. The normal Check also includes a small oracle test through cargo test --all-targets; it may test a merge candidate, not the exact head. Report its SHA separately.

## Matrix and interpretation

- Depth (number of nodes): 100, 1,000, 2,000, 5,000, 10,000 and 16,384, capped at the existing MAX_NODES. Number = 2, then Add 1 at each link; N nodes, N-1 edges, width one. No branches, clusters, scripts, geometry, persistence or edits.
- Requested Rust worker stack size: platform/runtime default (0 in output), 1,024, 2,048 and 8,192 KiB. Record RUST_MIN_STACK; the OS may round the request or impose a minimum. This is a pass/fail budget experiment, not a direct stack high-water or RSS measurement.
- Each matrix case is a separate process with a named evaluator thread. Construction/validation, evaluation, verification/drop stage markers are flushed so a process abort is attributable to a stage. A nonzero exit is not automatically a stack overflow: use stderr and status; timeouts are labeled separately. Each case has a 90-second wall deadline in the matrix runner; a timed-out case is killed/reaped. The single-case mode is intended for direct diagnosis and has no parent watchdog.
- Five fresh Evaluator instances per case, thread cap 1; no cache warmup measurements. Graph construction and validation before each case, not counted in wall time. Evaluation includes its own topology planning. Verify all outputs, exact scalar path [0], one item, numerical result i+2, computed=N and cached=0; verify timing records exist. Drop result and evaluator before a case is marked successful.
- Print every sample (outer wall time and engine elapsed time), then min/median/max wall time; no fragile latency threshold. First sample may differ from later samples due to allocator/OS warmup. Compilation, process startup, explicit validation, output assertions and destruction are outside wall-time samples.
- Highest passing depth is only the largest tested passing point, not a guarantee of every intermediate depth, an exact threshold, or the limit of arbitrary CAD graphs. A failing matrix exits nonzero only after collecting all cases.

## Current verification

Static review against fixed main API completed; local Rust/Cargo not available and direct git checkout DNS failed in the authoring environment. New exact-head matrix and CI results must come from actual workflow runs; report pending/failed/success separately. No fabricated timings, stack bytes, or new maximum.
