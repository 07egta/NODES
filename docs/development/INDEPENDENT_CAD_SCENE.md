# Independent CAD objects / #1062 and #403

## Document contract

The optional v1 `Project.cad_scene` holds document-local monotonic object IDs, single-value geometry, RGBA, a named layer, attributes, an affine placement and optional source slot. Empty never-used scenes are omitted; deleting the final object preserves the allocator high-water mark. Existing v1 files load unchanged. Old binaries reject a scene-bearing file rather than silently discarding objects. Undo/redo use existing full-project snapshots. Coordinates use the existing mm convention.

Geometry uses #638's bounded Bake codec. No tessellation is used as a substitute for exact geometry; unsupported periodic NURBS, helix, grid/T-spline cages, legacy ClosedSolid and G-code are refused. B-rep uses the existing STEP codec and its limitations. Positive-determinant affine placements are supported for point/curve/mesh, exact plane and NURBS surface, B-rep and polygon cages through existing code. Mirror, singular and nonidentity analytic-surface placements are explicitly rejected. Rendering caches are derived; the scene is the authority.

## Explicit operations

- `cad_insert`: independent geometry, no graph required.
- `cad_bake`: fresh evaluation of one primary-output slot (node, branch path, item index); retains original graph and metadata. A slot is not a stable topological correspondence: confirm it before refreshing.
- `cad_duplicate`: copy the exact stored local geometry, placement and all metadata to a fresh independent ID. The duplicate has no source link or downstream references; its revision starts at zero. Shared immutable payloads do not couple later edits. Normal size limits and cancellation still apply.
- `cad_replace_geometry`, `cad_set_transform`, `cad_set_metadata`: edit only the object. Geometry/placement changes increment its revision; source and reference snapshots are not automatically overwritten.
- `cad_reference`: create a baked Reroute node with the world-space geometry using the existing evaluator. It is a derived snapshot, not another mutable object. The v1 graph codec stores a snapshot for each reference; this is an intentional compatibility cost pending native reference evaluation.
- `cad_refresh_source` and `cad_refresh_reference`: explicit updates; preserve ID/metadata/placement and downstream wires respectively.
- `cad_detach_source` / `cad_detach_reference`: remove links without erasing geometry. Deletion is blocked while references remain. Missing source/changed/deleted reference nodes and outdated snapshots are diagnosable. The reference records a deterministic FNV-1a checksum of the bounded Bake JSON to detect accidental manual rebakes. It is not a security signature. Changed or pre-release unverified reference snapshots cannot be refreshed until explicitly detached/recreated; their stored geometry is retained.
- `cad_connect`: validates ordinary and wireless dependency edges plus potential refresh edges for verified reference snapshots only. Changed, missing and unverified snapshots remain diagnosable and cannot refresh; their non-executable links do not create false cycles. Graph-only callers must use the project-level entry point; ordinary save validates cycles too.

All operations stage a candidate, validate geometry and document constraints, check the normal save byte limit, then commit. Failed/cancelled edits leave the original project unchanged. Existing 1 MiB per geometry, 4 MiB graph Bake and 8 MiB project limits still apply, plus a 2 MiB CAD scene limit. New IDs are document-local, not subshape IDs; Undo/redo restore object content but preserve the allocator high-water mark, including on a new history branch and across subsequent save/reload.

## Integration boundaries

This PR provides a library/document increment, not a finished desktop CAD workspace. #1061/#1063 must wire scene-backed viewport, selection, CAD commands and reference diagnostics into UI; use `Project::cad_connect` or equivalent guarded project edits. The desktop frame rejects a graph edit that introduces a potential CAD refresh cycle before history/evaluation; direct library Graph callers still need the project-level guard or save validation. No external references or topology-ID resolver. Existing #1016 preview layer IDs are session-only; #1095/#1082 metadata and #1083 history are independent follow-up integration points. Experimental v2 port-graph evaluation is not a substitute for the primary-output reference contract.

## Verification

`cargo test --locked --test cad_scene`, then repository fmt/check/strict Clippy/test and Windows UI. Tests cover graph-free round trip, old v1, exact shape Bake from graph outputs and round-trip kinds/parameters, independent edits, source refresh preserving object ID/metadata/placement, graph reference refresh/detach, protection against manual rebakes after reload, deletion, cycles, cancellation, existing History, ID non-reuse after undo and history branching, and transformed SubD reference round trips retaining hard and semi-sharp edges. Local Rust toolchain and direct clone were unavailable; tests are authored, not verified. Retain draft and do not close #1062 or #403 until integration and exact-head CI complete.

Lifecycle follow-up: duplicate exact NURBS surfaces with metadata and placement, remove the original and retain the detached precise reference across native save/reload. Verify a genuine refresh cycle still fails atomically, while a manually changed snapshot may feed the source independently and cannot be overwritten by reference refresh. Existing codec and topological identity are unchanged.
