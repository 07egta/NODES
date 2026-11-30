# Open Source Evolution Ω02 — incremental evaluation

Base: main `220d0c30b52ae1900881662f07766599eca42dcd`.
Status: partial implementation, draft, not validated by Rust or GUI execution.
Authoring assistance: ChatGPT (GPT-6.2).

## Upstream survey and decision

| Source | Upstream manifest license | Declared Rust version on surveyed branch | Decision |
|---|---|---|---|
| [Salsa](https://github.com/salsa-rs/salsa/blob/master/Cargo.toml) | Apache-2.0 OR MIT | 1.95 | Red/green revisions and demand-driven queries are useful; do not introduce a direct dependency at this time. |
| [rust-analyzer](https://github.com/rust-lang/rust-analyzer/blob/master/Cargo.toml) | MIT OR Apache-2.0 | 1.98 | Study cancellation and immutable snapshots; not a library dependency. |
| [Rayon](https://github.com/rayon-rs/rayon/blob/main/Cargo.toml) | MIT OR Apache-2.0 | 1.85 | Candidate for a bounded persistent pool after measuring existing thread scheduling. |
| [petgraph](https://github.com/petgraph/petgraph/blob/master/Cargo.toml) | MIT OR Apache-2.0 | 1.85 | Candidate for graph utilities; existing validated compact DAG avoids an immediate graph migration. |

Manifest declarations checked on 2026-11-29. These are upstream branch declarations, not a full transitive license audit. NODES targets Rust 1.88. Older compatible Salsa releases might be evaluated separately. No upstream code was copied, no new crate or lockfile changes, no change to saved project format.

## Existing baseline

- Node cache keys already include kind, exact parameter bits, input IDs and revisions, and semantic extras. Successful equal results retain their revision (geometry by Arc identity). All nodes still undergo key validation and output bookkeeping.
- The existing evaluator uses level-based parallel misses, cooperative cancellation, bounded retained weight, and a latest-only worker mailbox. Geometry payloads are Arc-shared; the Tree branch containers are still cloned.
- Existing `tests/engine_perf_tests.rs` covers 100/1,000/10,000-node cold, warm, propagation cutoff and tail edits.
- Open PRs #251 (adjacency), #236/#238 (parallel worker reliability), #254 (tree repacking), #257 (paired performance CI), #242 (cluster wire validation) were inspected by changed filename. #242 also touches cluster.rs but its edits are in validation/evaluation, not the cache-key block. #251 also touches model.rs; this PR exposes only the existing position predicate.

## Changes in this increment

1. Cluster-definition identities exclude valid canvas position changes, preview visibility, and annotations (not used by internal graph execution). Preserve IDs, kind, order, all parameter bits, wires, source text, enable state, nesting, port definitions, names used in diagnostics, and valid/invalid position classification. Keep exact comparison instead of a potentially colliding hash.
2. External file reads (ImportMesh, ExactStepImport) receive an evaluator-request epoch rather than relying on path/mtime/size. Nested cluster dependencies transitively get fresh tokens when a reachable definition includes an active file reader. This prevents same-size/same-timestamp replacement and transient access failures from returning stale cached file data on the next evaluation. Metadata-only source_key remains a diagnostic helper. Explicit file export remains outside graph evaluation.
3. Preserve the existing revision propagation, cache budgeting and cancellation behavior. The file policy deliberately prioritizes correctness over warm-import performance: imports re-read on each requested evaluation even when unchanged. The scheduler does not watch files and the change does not promise a coherent snapshot across concurrent filesystem writes or multiple import nodes.
4. Regression coverage: Arc identity on presentation-only changes, invalid position recovery, diagnostic name changes, signed zero, file replacement with unchanged metadata, direct/nested import and recovery from a deleted file.

## Measurement

Run ordinary tests and the existing baseline:
```sh
cargo test --locked --test open_source_omega02
cargo test --locked --test engine_perf_tests -- --nocapture
cargo test --locked --release --test open_source_omega02 cluster_fanout_scaling -- --ignored --nocapture --test-threads=1
```

The new benchmark uses 100/1,000/10,000 instances of a single numeric cluster, with one thread to isolate identity maintenance. Reports cold time, 11-sample median and nearest-rank p95 for warm, presentation edit plus evaluation, and semantic edit evaluation, total logical output weight, and Linux process RSS before/after. RSS is not peak memory or cache-exclusive memory and is unavailable on Windows without further instrumentation. Evaluator wall time is not UI input-to-frame latency. Compare against main on the same hardware/toolchain with the benchmark adapted to omit the new cache-hit assertions, then report both timings and correctness. Do not extrapolate Grasshopper-relative speed from synthetic graphs.

## Next steps (not implemented)

- Bounded content snapshots or exact content comparison to recover safe import cache hits, with cancellation and I/O error handling; a distinct file-watcher layer to trigger evaluation.
- Separate pure deterministic/seeded, externally versioned, volatile, and explicit-effect node classifications as new time, random and remote nodes arrive.
- Demand-driven scheduling without altering full-evaluation diagnostics and budget contracts; persistent DAG index with validated topology change tokens; priority and cancellation generations.
- Persistent worker pool experiment (Rayon or standard library), bounded in-flight memory, deterministic publication and UI core reservation.
- Per-branch caching only for proven branch-local operations; cross-branch matching, Flatten/Graft and global reductions need full dependency tracking.
- Immutable shared Tree/branch containers and benchmarks with heavy meshes, cancellation, mixed edits, allocations, and Windows frame latency.

## Verification limits

The container has neither cargo nor rustc; direct git access failed DNS resolution. Source reviewed through GitHub connector. No Rust compilation, rustfmt, actual timings, memory measurement, Windows execution, or Grasshopper comparison has been performed. Do not merge before CI and regression review.
