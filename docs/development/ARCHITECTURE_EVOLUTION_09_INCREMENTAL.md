# Architecture evolution Ω09 — Incremental parametric geometry

## First implementation slice

The existing evaluator already tracks node input revisions, exact numeric parameter bits,
immutable Arc geometry, cancellation, per-node timing and cache weight. This increment
adds memoization *inside* recalculated nodes rather than replacing the evaluator.

- Reconstruct the previous and current effective matched argument streams at a path.
- Reuse only one-result geometry items for the explicit allowlist in engine.rs.
- Numeric/point identity is bit-exact (including signed zero); other values must
  reference the same live immutable Arc. No pointer address is persisted or hashed.
- Keep the old result and its effective input snapshot together in one cache entry.
- Re-run input validation, matching, per-item preflight, output budget and final tree
  validation even for memo hits. Errors discard the candidate memo. Cancellation
  is latched by the existing evaluator; no cancelled result is committed as success.
- Bound retained input memo weight globally to MAX_TOTAL_WEIGHT / 8 and per-node
  to 65,536. Divide the temporary memo budget among level misses deterministically.
  These are logical weights, not byte or RSS limits. Existing output cache budgets remain.
- Memo reuse is positional within the effective path and item stream. It does not
  infer persistent topology identity. Moving an item to a different path can miss.

## Locality contract

A primitive constructor, exact extrude/move/rebuild or affine move depends only on
its matched item tuple under the current engine contract. A change in another tuple
cannot change its geometry. Reuse requires the same kind and matching mode, successful
previous output, exact tuple equality and a one-output-per-item cardinality check.
Port transforms, broadcasts and ordinal matching are applied before comparison.

Do not extend the allowlist by assuming all operations are local. Boolean,
intersections, fillet, shell, healing, loft, cross-branch aggregations, whole-tree
operations, scripts, external I/O and clusters keep their existing evaluation paths.
A topological edit within a body can change neighboring incidence, trim curves and
classification and requires certified locality or full-body recomputation. A global
tolerance/backend change must invalidate any future cache that depends on it.

## Related work / PR reconciliation

- [#285](https://github.com/07egta/NODES/pull/285): demand-driven evaluation
  (src/demand_eval.rs). Distinct from item memoization.
- [#292](https://github.com/07egta/NODES/pull/292): cluster and external dependency
  correctness (src/cluster.rs). Needed independently for same-metadata file edits.
- [#281](https://github.com/07egta/NODES/pull/281): mesh/GPU locality (src/mesh_gpu.rs).
  Does not yet supply a shared geometry revision protocol.
- [#304](https://github.com/07egta/NODES/pull/304): shared native B-rep snapshot
  and adjacency. Snapshot-local IDs are not yet persistent topology names.
- [#309](https://github.com/07egta/NODES/pull/309): opt-in GPU batch engine.

Changed paths of #285/#292/#281/#304 inspected. No blind merge of draft or
unverified code. The branches can be reconciled after CI; this increment changes
only engine.rs, a benchmark and this record.

Architectural references (not copied or independently validated against upstream
executables): Salsa revision-based incremental queries, Graphite dataflow,
solidcore and NVIDIA USD BRep exact geometry, BLAKE3 content addressing.
This increment uses the existing standard library and SolidCraft bridge; no new
dependencies or third-party code. BLAKE3 content hashes are not implemented:
future keys require canonical versioned bytes and exact equality/collision
handling, not rounded geometry or preview-mesh fingerprints.

## Verification and performance

Regression tests in engine.rs cover one changed item out of 1000 both in separate
branches and in one branch; exact B-rep Arc reuse; a live Series/Graft/Box graph;
source error, cancellation and memo cleanup. Mesh results are compared against a
cold evaluation. The exact-box test checks Arc reuse, not independent B-rep
numerical equivalence.

Run:
```sh
cargo fmt --all -- --check
cargo test --lib geometry_reuses_
cargo test --lib exact_brep_outputs_are_shared_without_remeshing
cargo test --lib incremental_graph_graft_count_changes_keep_existing_meshes
cargo test --release --test omega09_incremental_bench -- --ignored --nocapture
cargo clippy --workspace --all-targets -- -D warnings
```

The opt-in benchmark emits cold and median-of-seven edit wall time, computed
and cached counts, output weight and logical mesh payload bytes for 100, 1000,
10000 independent Box nodes. It asserts 1 recomputation and N-1 whole-node hits
and Arc sharing. This measures the existing whole-node path, not the speedup
attributable to the new item memo. No wall-time or RSS results have been obtained:
the authoring container lacks rustc/cargo and direct git clone DNS failed.

## Remaining integration

1. Give each output port and persistent geometry entity a typed, versioned identity
   scoped to document/producer, with deletion and replacement invalidation.
2. Share unchanged B-rep face/edge payloads only after certified topology mapping
   and adjacency validation; do not infer identity from proximity or matching indices.
3. Key surface/trim tessellation by geometry revision, tolerance, algorithm and
   shared edge revisions. Expand dirtiness through incident faces; fall back to
   whole-body tessellation when the seam contract cannot be established.
4. Refit BVH only for unchanged primitive membership, otherwise rebuild. Validate
   bounds and compare collision queries against full rebuilds.
5. Apply GPU partial writes only with stable allocation, valid offsets, generation
   checks, device recovery, and a complete initial upload; discard old frame results.
6. Coordinate multi-output graph evaluation, per-port Data Trees and dependency
   versions. Publish preview snapshots atomically by generation and support a
   coarse-to-fine stage only when both stages belong to the same revision.
7. Measure warm/cold CPU time, RSS, GPU upload bytes and actual frame latency on
   Windows Intel Arc and additional hardware; compare equivalent cold results.

This is not a complete persistent-ID, BVH, GPU or NURBS-patch incremental engine.
Keep the PR in draft pending compilation, formatting, regression and performance
verification.
