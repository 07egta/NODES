# Immutable mesh transfer in Merge

Baseline: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. This is a local optimization of the existing legacy Merge node; no changes to Value, Tree, serialization, cache accounting, dependency scheduling, port IDs, or mesh topology.

The baseline copies all vertices and indices even for a singleton branch. A singleton now retains the original immutable Arc after the same size check; the existing checked_tree validation and logical resource budget remain in force. Multi-input branches still produce distinct geometry (including repeated instances) and reserve vertex/index buffers once after cumulative size checks. Empty branches are handled by the existing evaluator dispatch. Cancellation still prevents publication of an incomplete result.

## Reproduction and measurements

The baseline-compatible `mesh_merge_transfer_profile` test uses a 128-division plane and twelve Merge consumers; 1 and 8 workers, seven fresh evaluations per worker count. Copy the candidate's `tests/engine_perf_tests.rs` onto a detached checkout of the pinned baseline (do not change baseline production code), then run the same command at both revisions:

```sh
cargo test --locked --test engine_perf_tests mesh_merge_transfer_profile -- --exact --nocapture --test-threads=1
```

For process peak RSS on Linux, build the test first with `cargo test --locked --test engine_perf_tests --no-run`. Use the exact executable printed by Cargo and run it directly, not Cargo (replace the placeholder with that executable):

```sh
/usr/bin/time -v target/debug/deps/engine_perf_tests-EXACT_HASH mesh_merge_transfer_profile --exact --nocapture --test-threads=1
```

Repeat in separate processes on the same host, profile, compiler and architecture. Record maximum resident set size and raw output, and compare medians; no absolute timing threshold is asserted. The existing Check workflow also prints the candidate timing test with the other evaluator receipts. The printed peak-retained-geometry metric is the maximum across seven completed evaluations of unique mesh Vec capacities, counted by live Arc identity. It excludes tree overhead, allocator metadata, transient allocations and all other process memory; it is **not** peak RSS.

Expected deterministic change: 16,641 vertices × 24 bytes + 32,768 triangles × 12 bytes = 792,600 bytes of used geometry per mesh. Twelve unnecessary payload copies (9,511,200 bytes, approximately 9.07 MiB) are eliminated. The source remains live in both versions. Unique mesh instances should change from 13 to 1; actual capacities, wall-clock timings and process peak RSS must be measured rather than inferred. The budget still charges all logical outputs, even when they share the same Arc.

The regression module covers singleton identity, independent transform, ordered duplicate inputs and index offsets, sparse/empty branches, invalid output validation, cancellation, cumulative budget and parallel fan-out across edits. Run `cargo test --locked --lib merge_transfer_tests` and the ordinary CI checks.

Initial submission: container has no Rust toolchain or repository network access. No local timing/RSS or compile pass is claimed.
