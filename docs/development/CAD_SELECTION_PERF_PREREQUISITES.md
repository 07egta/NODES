# Independent CAD selection performance — prerequisite audit

Status: **BLOCKED for product optimization. Synthetic prototype only. Draft; do not merge or close issues.**
Audited main: `b6e148016e1a7a6c5827b76f21647addb8bc2685` (2026-12-08). Recursive tree returned 2,223 entries, not truncated.

## Actual source and coordination

- [main Project](https://github.com/07egta/NODES/blob/b6e148016e1a7a6c5827b76f21647addb8bc2685/src/persistence.rs#L28-L44) contains Graph and controls, not an independent CAD scene. The main tree has no `src/cad_scene.rs` or `src/app/cad_workspace.rs`.
- [main canvas](https://github.com/07egta/NODES/blob/b6e148016e1a7a6c5827b76f21647addb8bc2685/src/canvas.rs#L39) stores `BTreeSet<NodeId>`. [Box selection](https://github.com/07egta/NODES/blob/b6e148016e1a7a6c5827b76f21647addb8bc2685/src/app.rs#L1456-L1474) and [invert](https://github.com/07egta/NODES/blob/b6e148016e1a7a6c5827b76f21647addb8bc2685/src/app.rs#L1706-L1717) operate on graph node IDs, not independent CAD ObjectId. They are outside scope and remain unchanged.
- [#1128](https://github.com/07egta/NODES/pull/1128), open draft head `50d699bd93458db5ba3a139f1dc3dcf7feff859d`: workspace shell reuses preview selection; its own description identifies independent objects as a dependency.
- [#1134](https://github.com/07egta/NODES/pull/1134), open draft head `99aa98472eab0354d94b3a14da100149f8d5b67a`: independent scene/ID/save API, but viewport selection not integrated.
- [#1471](https://github.com/07egta/NODES/pull/1471), open draft head `0f0709de83fa3ecdfc2fdeb8e8bfe76d51000b61`: persistent layers and effective lock; renderer/picking not implemented. Its [scene limit](https://github.com/07egta/NODES/blob/0f0709de83fa3ecdfc2fdeb8e8bfe76d51000b61/src/cad_scene.rs#L18) is 1,024 objects; do not raise it here.
- [#1673](https://github.com/07egta/NODES/pull/1673) head `601dd8748f4a40c3f5c3d6db5e501bd2dae65152` and [#1680](https://github.com/07egta/NODES/pull/1680) head `fd2decf2fe6da8969fa22c1858611fe7a1e9b3cb` each use **Option<ObjectId>** for session-only list selection; not a viewport multi-selection. Both are open sibling drafts. Do not choose or edit either implementation.
- #1018 is node preview selection; #1418 is inherited session node-preview layer behavior. Neither is the independent CAD object collection.

Searches for selection, CAD mode, object selection, invert selection, #1061 and Japanese selection terms returned the above. Some searches returned GitHub API 403 rate-limit errors; this is not an exhaustive absence proof for all concurrent PRs.

## Reproducible synthetic experiment

Run `python scripts/benchmark_cad_selection_prototype.py` (standard library only, no dependencies or product imports). The benchmark compares two *provisional models*, not old and new NODES code. Both take a unique ordered selection; add appends first unseen candidates, remove preserves survivor order, invert traverses a supplied ordered eligible universe and deduplicates. This is an illustrative contract, not a verified product contract. Selection eligibility, locked/hidden/stale-ID rules, picking and document ownership remain caller responsibilities; no changes to them are proposed here.

Executed in Linux x86_64 container, AMD EPYC 9V74, Python 3.13.5. Fixed random seed 20261208; 10,000 distinct IDs, 5,000 initially selected, 12,000 candidates for add/remove (including duplicates), 10,000 eligible for invert. Five timed runs per model, alternating execution order; median wall time includes membership structure construction and result allocation, excludes input generation and correctness assertions. This is not a Rust, GUI, Windows, or product benchmark.

| Operation | Linear list model (ms) | Indexed model (ms) | Ratio | Result count |
| --- | ---: | ---: | ---: | ---: |
| Add | 416.022 | 0.547 | 761.2x | 10000 |
| Remove (all selected removed) | 164.955 | 0.305 | 540.9x | 0 |
| Invert | 341.136 | 0.634 | 537.8x | 5000 |

3,016 exact sequence checks passed: explicit duplicates, order, stale and empty IDs; 12 boundary model comparisons and 3,000 seeded comparisons. Each benchmark output is also checked for exact equality. Ratios depend on Python and workload; no claim about NODES performance or reduced allocations in the real app. Both prototype models construct new output lists. Expected indexed complexity O(n+m), extra memory O(n+m) worst case.

## Integration gate (not implemented)

1. Integrate #1128/#1134 and the relevant layer/selection owner; locate the actual independent multi-selection contract and characterize order (sorted ID, insertion order, or document order), stale IDs, duplicate commands, lock/visibility, active object, no-op and revision semantics. Do not introduce a second selection authority.
2. Only if profiling confirms repeated linear membership: keep the existing canonical ordered collection, use transient membership indexing for large batch adds/removes/invert or a maintained index if justified. Append unique additions in contract order, retain survivors in place, and build inverse from the existing eligibility iterator without iterating hash order. Prefer no allocation for no-ops, avoid cloning geometry/document, and do not change picking or lock rules. For small sets consider existing linear path after measurement. If already indexed, avoid an unnecessary rewrite.
3. Regression tests on actual product methods: empty/singleton, duplicates, repeated add/remove, no-op, existing order, locked/hidden/stale behavior per observed baseline, inverse twice under fixed eligible universe, document switching and deletion. Compare exact ordered sequences, active object, unchanged geometry, and history/revision behavior to actual baseline.
4. Benchmark Rust release builds on pinned old/new SHAs at valid scene sizes (1/100/1024 now; 10k only after separately approved capacity changes, or synthetic real selection collection fixture if supported). Measure median and tail, allocation count and peak bytes, sparse/dense/duplicate inputs, small-set regression, Windows Core Ultra target where possible.
5. Exact head fmt/check/Clippy/tests and Windows UI smoke. No main merge, no unrelated files, no issue closure.

Local environment has no rustc/cargo/rustfmt; git network DNS resolution failed. The script was executed locally, but NODES product build, tests and Windows GUI were not executed. The PR contains only this document and the synthetic script; no product optimization is claimed.
