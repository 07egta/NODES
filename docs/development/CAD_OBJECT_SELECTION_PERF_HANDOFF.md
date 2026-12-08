# Normal CAD object-selection performance: blocked handoff

Audit: 2026-12-08. This is a source audit and acceptance plan, not a performance implementation. Do not merge this Draft or close the umbrella issues on the strength of this record.

## Pinned baseline and scope

- Starting main: [b6e148016e1a7a6c5827b76f21647addb8bc2685](https://github.com/07egta/NODES/commit/b6e148016e1a7a6c5827b76f21647addb8bc2685), tree `496e07b724080bbcd595ca2779083987a77fedb4`, checked again before branch creation.
- Requested scope: existing normal-CAD object selection set addition, removal and inversion, with exact existing order semantics. No changes to picking, lock/visibility eligibility, node-editor selection, geometry, persistence, or resource limits.
- The main tree contains no `src/cad_scene.rs` or `src/app/cad_workspace.rs`. [WorkspaceMode](https://github.com/07egta/NODES/blob/b6e148016e1a7a6c5827b76f21647addb8bc2685/src/app.rs#L122-L135) lacks a normal CAD workspace. Main's [GraphCanvas::selected](https://github.com/07egta/NODES/blob/b6e148016e1a7a6c5827b76f21647addb8bc2685/src/canvas.rs#L38-L40) is a `BTreeSet<NodeId>`; [apply_box_selection](https://github.com/07egta/NODES/blob/b6e148016e1a7a6c5827b76f21647addb8bc2685/src/app.rs#L1458-L1474) and [invert_selection](https://github.com/07egta/NODES/blob/b6e148016e1a7a6c5827b76f21647addb8bc2685/src/app.rs#L1706-L1717) operate on graph nodes. Optimizing them here would change the excluded node-editor selection state, not the independent CAD object selection.

## Existing work inspected

| PR / pinned head | Relevant evidence |
| --- | --- |
| [#1128](https://github.com/07egta/NODES/pull/1128), `50d699bd93458db5ba3a139f1dc3dcf7feff859d` | [CAD workspace](https://github.com/07egta/NODES/blob/50d699bd93458db5ba3a139f1dc3dcf7feff859d/src/app/cad_workspace.rs#L269-L285) uses shared canvas node selection and existing box-selection routing. Its scope excludes the independent scene. |
| [#1134](https://github.com/07egta/NODES/pull/1134), `99aa98472eab0354d94b3a14da100149f8d5b67a` | [CadScene](https://github.com/07egta/NODES/blob/99aa98472eab0354d94b3a14da100149f8d5b67a/src/cad_scene.rs#L15-L28) defines persistent ObjectId and a maximum of 1024 objects, but no independent multi-selection collection or viewport selection integration. |
| [#1471](https://github.com/07egta/NODES/pull/1471), `0f0709de83fa3ecdfc2fdeb8e8bfe76d51000b61` | Layer/presentation stack on #1134, also [MAX_CAD_OBJECTS=1024](https://github.com/07egta/NODES/blob/0f0709de83fa3ecdfc2fdeb8e8bfe76d51000b61/src/cad_scene.rs#L18-L29); no renderer/picker integration. Preserve this PR's effective lock/visibility policy. |
| [#1673](https://github.com/07egta/NODES/pull/1673), `601dd8748f4a40c3f5c3d6db5e501bd2dae65152` | [Object list](https://github.com/07egta/NODES/blob/601dd8748f4a40c3f5c3d6db5e501bd2dae65152/src/app/cad_layer_menu/object_list.rs#L17-L44) stores a session-only `Option<ObjectId>`, explicitly not viewport selection. |
| [#1680](https://github.com/07egta/NODES/pull/1680), `fd2decf2fe6da8969fa22c1858611fe9e1e9b3cb` | Alternative list-filter candidate uses [Option<ObjectId>](https://github.com/07egta/NODES/blob/fd2decf2fe6da8969fa22c1858611fe9e1e9b3cb/src/app/cad_layer_menu.rs#L147-L160), not an ordered multi-selection. Do not duplicate either object-list candidate. |
| [#1018](https://github.com/07egta/NODES/pull/1018), `374430f951a9d66d4eaa9052359d2856f9fec1d2` | Preview picking and modes aggregate to source NodeId, not persistent object identity. Picking is excluded. |
| [#1485](https://github.com/07egta/NODES/pull/1485), `02e24271f0f6fc7e3920fcff39836aa956ac1acb` | Independent scene/work-plane creation integration explicitly lists persistent CAD display/selection as unfinished. |

Inspected the actual changed-file lists of #1128, #1134, #1673 and #1680, the source above, and open PR searches for selection, object selection, CAD, invert, performance, and cad-selection-set. Searches are a snapshot, not an exhaustive lock. No dedicated independent multi-selection implementation was found in this audit. Do not touch any owner branch.

## Blockers and next increment

1. Integrate the existing CAD workspace and independent scene, then identify the authoritative independent-object multi-selection implementation in the resulting revision. Establish actual API and callers for add, remove and invert. If it still does not exist, coordinate a separate feature task; an optimization cannot supply its own invented baseline.
2. Capture the existing order contract (observable iteration, primary/active object, command argument order, duplicate handling, invert universe and order, stale ID handling, empty operation behavior) from the actual code and regression fixtures. Do not presume sorted order or insertion order. Do not introduce a new lock or picking policy.
3. Use the existing accepted target IDs and ordered universe as inputs to the selection mutation only. If the baseline proves to use linear duplicate searches, consider ephemeral membership sets for batches with stable output order, in-place retain for batch removals, and a stable traversal for inversion. For tiny operations keep a cheap existing fast path if measurements justify it. A permanent membership index would require explicit invalidation and invariant tests; avoid introducing one unless needed. Never emit hash iteration order as observable order.
4. The audited scene cap is 1024. Do not raise it in this PR: it is a separate storage/validation/renderer capacity decision. Benchmark 10,000 synthetic eligible ObjectIds at the actual selection collection boundary once it exists, clearly label that result as a microbenchmark, and separately measure valid document-level workloads through the supported cap. If a later approved scene revision admits 10,000 actual objects, add the real document-level comparison.

## Regression matrix after the baseline exists

For each operation run the original implementation as the oracle and compare exact ordered IDs plus any active/primary ID and observable selection-change semantics, not just set equality.

| Case | Fixture |
| --- | --- |
| Empty and no-op | Empty universe, empty selection, empty delta; add an already selected ID, remove an absent ID; no mutation where the old implementation has none. |
| Addition | Partial overlap, repeated IDs in one batch, unsorted and sparse IDs; first/last order as established by oracle. |
| Removal | First, middle, last, all and none; duplicate removal requests; surviving relative order and primary selection as established by oracle. |
| Inversion | Empty, full, partial, irregular universe order; invert twice only where the baseline contract guarantees it; compare both ordered results. |
| Eligibility | Existing eligibility callback/caller and hidden/locked/stale IDs; no new eligibility rules or changes to picking. |
| Sequence | Deterministic mixed operation stream, compare after every operation; document switching, deletion and restoration via existing paths. |
| Isolation | Node-editor selection, command history, geometry, persistence unchanged; existing pick/layer tests still pass. |

## Reproducible performance protocol (not executed)

- Compare pinned baseline and candidate built with the same Rust version, release profile, target, CPU and OS; record source SHA for each. Disable UI/picking/geometry work for the selection-only microbenchmark.
- Use 100, 1000 and 10000 unique sparse IDs; empty, half-full and full initial selection; add/remove batch sizes 1, 100, half the universe and full universe; mixed and duplicate-heavy requests. Invert half/full/empty selection. Keep the same ordered input and clone/setup outside the measured region for both variants. Also record an end-to-end valid-scene measurement separately.
- Warm up; run repeated samples (at least 30); alternate old/new measurements and record median/p95, units, CPU/OS, repetitions and exact fixture seed. Consume the result with `std::hint::black_box`; check output equivalence outside each timed region. Report old/new times, ratio and any observed allocation/memory changes only when measured; do not make wall-clock thresholds flaky CI assertions.
- Run cargo fmt --all -- --check, cargo check --locked, cargo clippy --locked --all-targets -- -D warnings and cargo test --locked in accordance with repository CI; run the focused release benchmark with --nocapture. Record GitHub Check jobs and actual checkout SHA (a PR merge-ref run is not itself a standalone exact-head build). Validate Windows interaction when the actual independent selection path exists.

No code, tests, benchmark timing or performance improvement is claimed by this audit. No main merge or auto-merge. The follow-up must first resolve the missing target implementation, preserve the observed contract, and attach actual measurements to a new candidate or this task's continued work.
