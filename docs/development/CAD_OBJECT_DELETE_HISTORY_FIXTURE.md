# Independent CAD deletion: history and selection fixture

Start-of-task main: `ce63f51c848f4d91eea199396165a292f2e11f2d`.
Existing Draft #1925 head before this increment: `2821a3f71f72410b43b44ea9cf5bf45ed0519b70`.
Stacked base: #1863 (head `f81c1bd914403585e0a8fe44d1c83351ba5faeb1`), on #1471 and #1134.
Main does not contain the independent CAD scene or its selection panel. No independent scene or history system is reimplemented.

## Contract

- One or many selected independent CAD objects: all-or-nothing removal, one existing history checkpoint; source graph (including baked data and wires) stays unchanged.
- Empty, stale, locked, or referenced selections: existing no-op/refusal behavior; no partial mutation. A no-op must not clear Redo.
- Undo restores the exact project, IDs, geometry and metadata. CAD selection is session state; restored objects are not automatically selected.
- Redo removes the same objects, pruning only IDs that disappeared; surviving selected objects and their properties remain valid. Undo also prunes IDs removed by restoring an older snapshot.
- Existing project history, node deletion, serialization, evaluation and geometry APIs are unchanged.

## Run

```sh
cargo fmt --all -- --check
cargo test --locked --bin NODES cad_selection_properties::tests -- --nocapture
```

The existing exact-head workflow checks out and records the PR head on Linux and Windows. The added headless egui fixtures exercise the actual deletion button and application Undo/Redo handlers using the existing EditTracker. They use a real nonempty baked source graph and a connected sink, direct CAD points and a surviving selected object. This is not native viewport/picking or OS keyboard coverage.

Manual integration check after dependencies land: open an independent CAD document with one baked object and two direct objects; choose the baked object in Display > CAD layer/attributes, delete, Undo, select the restored object and one survivor, Redo. Repeat with two objects selected. Inspect the scene IDs, selection count, property rows, source nodes and wires at each step. Delete-key routing and independent viewport rendering/picking are not integrated by this PR.

Local execution is unavailable (Rust/Cargo/rustfmt absent; direct GitHub DNS failure). Report exact-head CI separately; never substitute an earlier green run for the new head.
