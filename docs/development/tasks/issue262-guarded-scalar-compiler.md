# Issue #262 — guarded scalar graph compiler, first graph-level increment

Base: db4e2d07ffa13e790e50d19e52a29ba082d2fdcd. Refs #262. Do not close the umbrella issue.

## Audit and ownership

- Merged #280: Expression node's checked register IR, ordered CSE and folding. Reused, not replaced.
- Merged #285: explicit output-directed evaluation. #838 is open and addresses its remote dependency closure; do not duplicate or automatically prune the full graph.
- Closed, unmerged #132 only changed the architecture task document.
- Open #934, #937, #976 own level/dependency indexing, cache budgets and CPU scheduling. This increment only inserts a kernel selection hook into both existing dispatch paths; reconcile the hook if those PRs merge first.
- Open #974 owns AVX math batches; #885 owns GPU buffer reuse and routing (#163/#164/#171). #982/#983/#1015 own broader benchmarking and Windows telemetry. Do not duplicate those implementations.

## Contract

Compile an immutable borrowed Graph to an ordered, typed f64 instruction set for Number, Add, Subtract, Multiply and Divide. Operands are literal bit patterns or stable native NodeIds. Compilation only uses pure, successful reference item kernels. Fold cache keys include operator and ordered operand bits; dynamic CSE keys include the exact ordered source IDs/literals. No commutative canonicalization, reassociation, FMA, approximate equality or implicit GPU conversion.

At execution the existing evaluator owns dependencies, cache keys, cancellation latch, threads, resource checks, revisions and output/error publication. The plan guards the actual published upstream results: each must be a finite single Number on path {0}, with normal input bounds. The fast path combines input extraction, trivial matching and item dispatch; it reuses the reference item kernel and final tree checks. Every uncertain input, non-root path, list, empty branch, explicit transform/matching, error, disabled/baked/custom node, random source, multi-output adapter or side effect remains on the appropriate existing reference path. An opaque source may feed an eligible operation only if its *actual* result passes the guard. No node or wire is removed; all editor-visible outputs and the original error/budget ordering survive. CSE does not bypass a representative's failed result, or block waiting for an unpublished concurrent result.

The feature is opt-in through the library: compile once with ScalarPlan::compile(&graph, &stop), then call Evaluator::evaluate_compiled(&plan, &stop). The standard evaluate method is unchanged semantically; the same cache can be used between modes. The immutable borrow prevents stale plans on edit; compile again after editing. No new dependencies, persistence format, GPU scheduling, port model, UI, or cluster control flow.

## Reproduction

- Editable fixture: examples/optimization/02-scalar-compiler.morph.
- cargo test --locked --test graph_compiler
- cargo test --release --locked --test graph_compiler compiler_paired_benchmark -- --ignored --nocapture --test-threads=1
- cargo fmt --all -- --check
- cargo check --all-targets --locked
- cargo clippy --all-targets --locked -- -D warnings
- cargo test --all-targets --locked

The release benchmark alternates baseline and candidate order over 11 fresh evaluator pairs at 1,000, 10,000 and MAX_NODES (16,384), using a reused plan and separately recording compilation time. It compares all results, including numeric bits, outside the measured interval. It reports p50/p95 and a first-run estimate, not an assertion of speedup. Native 100k graphs exceed the existing limit; lifting it belongs to resource/graph work. The benchmark covers an intentionally repeated mixed folded/dynamic arithmetic workload, not all CAD graphs or GPU transfers.

## Remaining

No automatic dead-node removal (all native outputs observable); no general cross-node fusion of tree/list or geometry kernels; no new SIMD backend or scheduler; no native multi-output compilation, incremental patching of an edited graph, RSS or GPU transfer benchmark. A safe demand-rooted optimizer must coordinate with #838 and the native multi-port contract. Product rollout and measured CPU/GPU wins are not claimed.

Authoring environment has no Rust compiler or network checkout. Tests and benchmark are added, not locally executed. Keep this PR draft until exact-SHA CI and independent performance measurements are available.

## Follow-up: compact plan and measurement boundary

The original head 57037a7f18938e7c7564352367b80dbb995b6b4d failed rustfmt in tests/graph_compiler.rs (Check run 47837159887); all subsequent steps were skipped. This follow-up applies the four reported format corrections, keeps the original evaluator hook unchanged, stores retained instructions in a sorted contiguous vector with sparse-ID-safe binary search, and exposes a conservative GuardedCpuF64/Reference eligibility report and retained-plan byte count. GPU and SIMD are not silently selected: exact f64 semantics must be preserved, and #974/#885 own those backends. Runtime guards remain authoritative.

Additional sparse/reordered-ID and noncommutative dynamic CSE test checks independent results and fallback eligibility. The existing release paired benchmark now reports retained IR bytes separately from timing. Run isolated RAM comparisons with:

`cargo test --release --locked --test graph_compiler compiler_memory_benchmark -- --ignored --nocapture --test-threads=1`

This launches independent test processes in AB/BA order for a 10,000-node fixture, reporting Linux process VmHWM (KiB) including startup, graph, compilation and evaluation; unavailable metrics are None, not zero. Windows working-set evidence remains separate (#1015). Retained vector bytes do not include temporary compilation maps or allocator overhead. No speedup or RAM reduction has been measured in this authoring environment. The previous check result does not validate the new head.

The second follow-up latches one-shot compilation cancellation and adds non-ignored 10,000-node differential correctness plus seeded-random list/root-scalar transitions with cache reuse. The 10,000-node test is a correctness gate, not timing evidence. No native multi-port contract is assumed before #1117/#1130/#1165 integration.
