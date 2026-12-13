# Variable-output order and endpoint-identity boundary (2026-12-08)

Pinned start-of-task main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.

## Result

The current `src/multi_port.rs` defines `declared_outputs(NodeKind)`: a fixed primary Result plus X/Y/Z for Point-valued kinds or A/B for Dispatch. `PortRef { node, port }` and the tagged experimental `PortProject::wires` identify routes. The current main does **not** expose an instance-level mutable output declaration collection, append/reorder/delete API, or retired-port lifecycle. Reordering a local array of output metadata is a **display simulation only**, not a product operation.

Existing Drafts #1604 and #1609 already test rejection of unsupported dynamic declarations and supply broader proposed lifecycle scenarios. This focused supplement does **not** duplicate their source files, introduce a new graph representation, change SDK/ABI, or claim executable dynamic edits. Native model implementation is separately owned by unmerged #1117/#1447.

## Fixture

`tests/variable_output_order_identity_dec08.rs` uses the *current* public `declared_outputs`, `PortProject`, and `PortEvaluator` APIs. It checks declaration IDs, types and labels; reverses a **view-only** declaration list; asserts saved fan-out wires remain bound to the same explicit `(NodeId, PortId)`; saves/reopens a tagged project and checks distinct numeric sink sentinels 11/29/73/11; rejects a made-up added ID without mutation; and disconnects a single sink without changing other connections or the fixed declaration.

## Future implementation acceptance requirements (not implemented here)

1. **Append:** new port gets an immutable fresh ID; existing wires retain their exact source `PortRef` and evaluated values.
2. **Reorder:** order is metadata only; never route by presentation index or display label, including duplicate labels.
3. **Delete (unwired):** remove only that declaration after validation, retain remaining IDs, Undo/Redo and save/reopen exact identity.
4. **Delete (wired):** explicit policy and confirmation for every affected edge, with atomic rollback on cancel; never implicitly attach a survivor with the deleted slot index.
5. **Re-add:** never recycle a retired ID while old serialized wires/history/gestures can refer to it; reject stale operations.
6. **History/persistence:** Undo/Redo and tagged reopen reproduce both declarations and endpoint wiring; unknown declarations fail explicitly rather than silently being dropped.
7. **Boundary:** primary fixed port ID remains 0; no silent v1 downgrade of unsupported secondary wires; preserve existing graph permissions/limits.

Independent future integration fixture should exercise: A/B/C each with different sink sentinel values, duplicate display labels, insert before a wired B, reorder C/A/B, cancel and confirm delete B with multiple downstream wires, Undo/Redo across save/reopen, and delete/re-add with a fresh ID. The acceptance fixture must target a **real mutable-output API** once landed; an in-memory UI list reorder does not establish runtime support.

## Commands and verification

```sh
cargo fmt --all -- --check
cargo test --locked --test variable_output_order_identity_dec08
cargo clippy --all-targets --locked -- -D warnings
```

Existing `.github/workflows/windows.yml` runs `Check` on develop-branch pushes and pull requests, including Linux/Windows all-target tests. PR checkouts generally use GitHub's synthetic merge SHA, while the develop push verifies the exact branch HEAD. An observed successful HEAD check is required before reporting CI success. No local Rust execution or interactive Windows port-reorder validation is claimed by this documentation.
