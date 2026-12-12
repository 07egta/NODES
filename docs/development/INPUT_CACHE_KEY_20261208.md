# Evaluation input identity audit (2026-12-08)

Pinned starting main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.

## Findings and boundaries

- The current `src/engine.rs` Key is already collision-free for ordinary
  connected values: it compares kind, exact parameter bits, ordered input
  names, upstream node IDs and their output revisions, remote source/revision,
  and extra semantic identity. No list, Data Tree, or geometry-content hash is
  computed on a cache lookup. Do not add one.
- `same_output` compares path/item order and number/point bits exactly.
  Immutable geometry uses conservative Arc allocation identity. Unchanged
  geometry sharing and numerical equality are not inferred from a digest.
- Cluster identities compare full definition signatures before issuing
  revisions; this is not hash-only equality. Demand and experimental lowered
  port graphs delegate to the same Evaluator.
- A fixed value is an exception: the key owns its JSON. The pinned comparison
  traversed that JSON before checking the cheap parameter/input/revision
  fields. In addition, serde_json number equality can collapse signed zero.
- This candidate checks the cheap fields first and compares fixed JSON
  recursively with exact float bits. It adds no digest, pointer-address
  cache, or eviction policy. Equal-length, equal-weight, empty-path and
  signed-zero changes must not return stale results.
- #937 owns cache admission/eviction and does not edit Key::matches.
  #1130 owns native port evaluation; #934/#976 own scheduling/dependency
  indexing; #1181/#1183/#1184 own evaluator measurement, incremental
  branches and retention respectively. This change is not a replacement
  for those PRs. Shared engine.rs changes need integration review.

## Qualification and performance

Run the following on the exact candidate checkout:

```sh
cargo test --locked --lib engine::cache_key_regressions:: -- --nocapture
cargo test --locked --lib cache_key_workload_measurement -- --ignored --nocapture
```

The ignored informational measurement calls the actual candidate Key and
the original comparison order on the same fixed values: 12,000 numbers,
512 branches x 16 numbers, and a 20,000-vertex mesh. It compares equal keys
and cheap parameter mismatches, uses black_box, one warmup, five alternating
AB/BA pairs of 64 comparisons each, prints every ns/op sample and the median.
It is a key-only microbenchmark in the default repository test profile,
not full graph timing or a Windows GUI performance claim. No timing threshold
is asserted; warm-hit regression must also be considered. The separate
Windows workflow verifies the literal PR head before running the tests.

Theoretical work removed on a cheap mismatch: traversal of the fixed JSON
is skipped entirely. Normal upstream revision checks already avoid payload
traversal and remain unchanged. A fixed payload that actually changes must
still be compared; no hash collision can bypass the exact check.

**Measurement status at submission:** no local Rust toolchain or direct
repository network access in the execution environment. Actual Rust timings,
formatting, lint, and Windows/Linux test results must come from CI. Do not
claim a speedup or completed qualification until the exact run is available.
