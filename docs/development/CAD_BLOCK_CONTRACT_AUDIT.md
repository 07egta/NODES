# CAD block contract audit

This audit extends the session-local API in PR #1092. It does not create a second block store or change document persistence, object identity, rendering, or geometry kernels.

## Supported by the current BlockStore API

| Contract | Result | Evidence |
|---|---|---|
| Multiple placements of one definition | Supported; each placement stores a separate instance handle and affine transform while geometry remains Arc-shared | `repeated_placements_share_geometry_and_keep_independent_transforms` |
| Independent placement edits | Supported through `set_transform`; changing one instance does not change another | Same fixture |
| Definition replacement | Supported; all direct and nested instances resolve the replacement through the same definition handle | `definition_replacement_updates_direct_and_nested_placements` |
| Nested transforms | Supported; parent and member transforms compose as affine matrices, with the child applied first | Existing unit fixture `nested_transforms_are_composed_in_parent_child_order` |
| Broken definition references | Rejected on insert, retarget, and definition replacement; deletion is blocked while direct or nested references remain | `deleted_or_retargeted_references_never_leave_a_dangling_definition` |
| Cross-store handles | Rejected even when two stores have the same local numeric sequence | `handles_from_another_store_are_rejected_instead_of_aliasing_local_ids` |

## Explicitly unsupported contracts

- **Persistence and save/reload:** `BlockStore`, `DefinitionId`, and `InstanceId` remain session-local. No `.morph` schema, codec, migration, persistent-ID registry, or save/reload guarantee is added here.
- **Scene/document ownership:** no GUI block browser, document-level object table, selection, layer/material/visibility attributes, object editing, or automatic refresh integration. The scene-object contract remains with #1062.
- **Undo/redo:** store mutations are not connected to the document history or transaction system.
- **Assembly constraints:** no mates, joints, solver, parametric constraints, or motion relationships.
- **GPU instancing and renderer integration:** placements are CPU-side descriptors; no GPU buffers, draw batching, picking, or renderer path is changed.
- **External references:** no file links, watchers, relink, offline package resolution, or missing external-file recovery.
- **World-space materialization:** `explode` returns the original geometry value plus a composed transform. It does not mutate or transform the underlying NURBS/B-rep/SubD kernel object.
- **Graph-tree preservation:** `define_from_tree` intentionally snapshots values in deterministic branch/item order and discards branch paths; it does not retain a live graph link.

## Fixture interpretation

The integration tests use analytically known translations and points, plus Arc pointer identity for shared mesh storage. They test the public crate API rather than private implementation helpers. Missing references are tested as rejected operations, not as a persisted broken-link recovery workflow; the latter does not exist in this session-only store.

Run with:

```sh
cargo test --test cad_block_contract
```

No new dependencies are required.
