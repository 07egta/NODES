# Evaluator measurement (measurement-only)

Refs #1043, #262, #265; no issue closure. Base inspected: 1daf5712ac431d53aad5bdc8fa8db1e64cde10f5.

## Scope and coordination

- Main already has per-node inclusive timing and cache counts in src/engine.rs, three-scale cutoff tests in tests/engine_perf_tests.rs, dependency/hotspot reporting in src/diagnostics.rs, and the opt-in paired regression workflow (#257).
- #1130 native port evaluator, #1165 tagged endpoint reference, #838 demand planning, #937 cache budget, #934 dependency indexing and #976 scheduler are independent product work. Do not merge or duplicate those implementations here. This harness observes the **current legacy main evaluator**, not native port-level performance.
- No shipped code, Cargo dependency, existing tests, evaluation algorithm or UI changes. A separate measurement-only workflow runs the full matrix in the dev profile; existing workflows remain untouched. Detailed probes are generated only in an explicitly requested disposable detached checkout. Anchor mismatch fails before creating it; update anchors after reviewing any changed upstream implementation.

## Reproduce

From a clean checkout of this PR (Rust toolchain matching the repo's CI; same machine and release profile for both runs):

    cargo run --release --locked --example evaluator_measurement -- --quick
    cargo run --release --locked --example evaluator_measurement -- --full > ../evaluator-baseline.jsonl
    python3 scripts/evaluator_measurement.py prepare ../nodes-evaluator-probed
    cd ../nodes-evaluator-probed
    cargo run --release --locked --example evaluator_measurement -- --quick
    cargo run --release --locked --example evaluator_measurement -- --full > ../evaluator-probed.jsonl
    cd -
    python3 scripts/evaluator_measurement.py report ../evaluator-baseline.jsonl ../evaluator-probed.jsonl > ../evaluator-report.md

Use a separate target directory per checkout (Cargo's defaults are separate); do not set a shared CARGO_TARGET_DIR. On Windows use separate PowerShell paths or a UTF-8 shell for redirected JSONL (Windows PowerShell 5 redirection can produce UTF-16; Python expects UTF-8). Keep raw JSONL plus report, toolchain, OS, CPU model, power mode, commit SHA and build settings. Compare only matching machine/configuration/SHA. Remove the disposable checkout with git worktree remove --force ../nodes-evaluator-probed after collecting evidence.

## Matrix and oracle

100 / 1,000 / 10,000 nodes, Number/Add chain and independent five-node Series/Graft/Flatten/Reroute/Add groups (8 numbers per group, bounded tree sizes), one and four worker caps. Each configuration has one unreported warmup and three fresh-evaluator trials (quick: one trial at 100 nodes). Cold means empty evaluator cache, not cold process or filesystem. Warm uses unchanged graph; dirty_tail edits exactly the final Add. Assert every node's numeric outputs, branch count, timing validity, cache flag and cold/warm/dirty computed/cached counts outside timed intervals. The matrix emits JSONL with SHA, phase, per-node timing, branches/items, cache hit fraction and raw samples; report displays median, nearest-rank p95 and top ten nodes per case. With three trials p95 is simply the maximum; use more repetitions for tail claims.

## Detailed phase semantics

Temporary source probes use monotonic Instant and relaxed atomic sums/counts; no per-event I/O, no new locks. Reset/snapshot outside each measured evaluation; one graph evaluation at a time, all scoped workers joined before snapshot. These are inclusive sampled operations, summed across threads, not additive wall-clock fractions. The baseline binary remains uninstrumented.

| Probe | What is actually measured |
|---|---|
| topological_nodes, remote_sources, levels | graph-level dependency work (validation/order, remote index, batching) |
| cache_hit_clone, cache_store_clone | existing cached result retrieval and publication clones (Arc payloads remain shared) |
| cow_into_owned | selected existing Cow conversions, including reroute; includes moves, not a byte/copy counter |
| input_resolution_inclusive | node_inputs (lookup, defaults, transforms, type/range validation); includes tree_transform when called there |
| tree_transform | existing flatten, graft and input apply_transform call sites |
| branch_matching, item_matching | branch setup and iterator next calls, item iterator creation and next_into; excludes kernel work |
| result_mutex_acquire | time from before existing worker result cell lock until return; includes uncontended acquisition and clock overhead, not pure contended wait |

A zero call count means no observed invocation (e.g. serial or warm lock path), not proof that lock contention is absent. Copies internal to kernels, allocator overhead, other locks, cluster internals and scheduler wait are not separately attributed. Probe overhead can be significant for tiny operations; no regression threshold or speedup claim from probed totals. The uninstrumented wall time is the performance baseline.

## Automated evidence

The dedicated `Evaluator measurement` workflow checks out the exact PR head, runs the full uninstrumented and disposable-probed matrix in the dev profile (not release), then saves both JSONL files, the Markdown report and environment details as an artifact. It deliberately does not enforce a speed threshold. The quick independent oracle also runs as an example unit test in the existing all-targets Check. Release results still require the commands above; compare matching profiles and machines only.

## Verification status

Source-anchor counts checked against pinned main. The first Check on a5ad771dca7c7b46a63eb7d9193a2ae304eb962d failed at rustfmt; this revision applies the exact reported formatting changes. Rust compilation, actual benchmark runs, fmt/Clippy and Windows execution remain unverified until the corresponding new-head jobs report results. This is a draft measurement-only contribution; do not treat it as a completed performance result or close #1043. The existing engine-perf workflow is opt-in and skipped for draft PRs; normal Check does not itself run this full release matrix.
