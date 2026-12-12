# Independent CAD type selection — integration contract

## Dependency and baseline
- Audited main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.
- Stacked on #1471 (`0f0709de83fa3ecdfc2fdeb8e8bfe76d51000b61`), which depends on independent scene #1134. Main does not contain independent CAD objects or their persistent visibility/lock state.
- #1128 owns ordinary CAD workspace; #1018 owns node-preview viewport selection. #1673/#1680 own **object-management list filtering** (not geometric CAD picking). Do not use node IDs or treat the list filter as viewport selection.
- No changes to spatial/pixel picking, renderer, exact geometry, evaluator, object IDs, persistent layer inheritance or document schema.

## API
`CadSelectionFilter` is session-local, defaults to all six supported types, and can explicitly allow/deny each:
- Point / Curve / Surface / Mesh / Solid (existing B-rep) / SubD (existing Cage).
- `accepts(scene, object_id)` rechecks **effective** visibility and lock flags for the object and all ancestor layers, then compares the existing serialized Bake item kind without materializing geometry.
- `eligible_hits` post-filters ordered native CAD `ObjectId` hit candidates without altering hit order (including overlapping choices). It intentionally preserves duplicate candidates.
- `retain_eligible` can prune a session's selected `BTreeSet<ObjectId>` after deletion, layer changes or filtering.

**Do not pass `NodeId` candidates from the current preview into this API.** There is no independent CAD-object picker/selection owner integrated into #1471 or main yet, and this draft does not falsely attach a UI that would operate on node-preview selection. Once #1134/#1471's scene is rendered and a native `ObjectId` hit stream is available, call this gate after existing picking and before selection mutation, then revalidate before command execution. UI checkboxes/toolbar and viewport interaction remain an explicit integration dependency.

## Reproducible fixture
```sh
cargo test --locked --test cad_selection_filter
cargo test --locked --test cad_layer_presentation
cargo fmt --all -- --check
```

`tests/cad_selection_filter.rs` checks default/empty/point-only filters, inherited hidden/locked parents, local hidden/locked flags, mismatches, missing IDs, overlap order, stale selection pruning, document serialization independence and deleted IDs. All six registered variants and their user-facing labels are asserted. A mixed actual-geometry fixture constructs point, exact circle, exact NURBS surface, triangle mesh, B-rep box and SubD cage through the existing CAD insertion API; it exercises each single-kind filter, empty selection, allow-all reset, ordered candidates, pruning and save/reopen without changing document content. Native viewport hit testing and UI are still blocked on the integration above; the fixture feeds object IDs, not synthetic pixel/ray hits.

## CI and Windows acceptance
- GitHub Check must be inspected for **this draft's exact head**. The standard pull-request workflow may checkout a synthetic merge commit; do not conflate its checked-out ref with this head.
- With #1134/#1471/#1128 integrated, create six independent shapes (point, curve, surface, mesh, exact B-rep, SubD), enable each type individually and click/rectangle-select overlapping shapes. Verify that hidden and ancestor-locked candidates are excluded, switching the filter does not mutate the document, stale selections are dropped, and node-preview picking is untouched.
- No physical Windows UI, accurate-hit-rate or performance benchmark is claimed until explicitly observed.
