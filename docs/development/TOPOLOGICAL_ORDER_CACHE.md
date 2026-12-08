# Evaluator topological-order reuse

Base: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. Draft only. No changes to result-cache keys/revisions,
dirty-node selection, level grouping, parallel execution, graph serialization,
or ordinary Graph validation callers.

The stock evaluator calls Graph::topological_nodes for every evaluation. This
builds sorted node references, validates inputs, allocates adjacency and indegree,
and runs Kahn traversal even on a parameter-only edit. The evaluator now retains
one successfully validated order. Exact node ID/kind/storage order, port/source
pairs and remote channel/fixed-state equality are required. No hash-only matches
or mutation revision are assumed. Each hit still validates mutable parameters,
position/name and next_id with the stock validation rules. Failure falls back to
the original path, preserving error order. The original level computation and
result-cache decisions are untouched. Current-node references are reconstructed
from bounded indices, never retained between graph snapshots.

Storage-order changes conservatively rebuild; sparse IDs do not size allocations.
Remote channel snapshots are capped at 1 MiB; larger inputs use the old path.
One previous topology is retained, not a multi-document history. This targets
the ordinary Evaluator, not Cluster internals or native multi-output drafts.
Warm validation remains O(V+E plus parameter/name checks), so it is not O(1).
Cold capture has additional cost; no speedup is asserted without measurement.

## Reproduce

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --lib engine::order_cache::tests
cargo test --release --locked --lib engine::order_cache::tests::benchmark_order_cache -- --ignored --nocapture --test-threads=1
```

The focused tests compare exact order to the stock sorter, exercise real
Evaluator outputs, same-size rewires, cycles, sparse/reordered IDs, malformed
fields/ports, remote renames/fixing/duplicates, empty graphs and cancellation.
A test-only sort counter checks that warm calls actually skip Kahn traversal.
The ignored benchmark alternates 21 paired stock and warm measurements for
100/1k/10k dense and sparse nodes, with parameter edits and exact order checks.
It prints cold capture and median times; no flaky speed threshold is enforced.
This isolates order generation, not end-to-end evaluation, and is not a claim of
whole-application speedup. Run it on the same compiler and machine for comparison.

## Parallel PR boundaries

#934 remote indexing/level calculation, #1185 graph adjacency, #1210 cycle
diagnostics, #976 dispatch, #937 result-cache policy, #838 demand evaluation,
#1130 native ports, #1181 measurement. The engine change is limited to a
private cache field/module and its one call site; model changes only extract
the non-wiring validator. Shared-file integration review is still required,
particularly #1185/#1210's topology loop. No dependency on unmerged PRs.

Local compilation/timing unavailable in the submitting environment (no Rust
toolchain or direct repository network access); see the Draft PR for exact-head
CI status. An unrun benchmark is not measured evidence.
