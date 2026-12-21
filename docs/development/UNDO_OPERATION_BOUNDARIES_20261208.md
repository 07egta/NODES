# Desktop Undo/Redo operation boundaries (2026-12-08)

Base: `29305e2b9b9015ac1143966cab004438eed03623`. This audit tests completed edits on the existing desktop Project, EditTracker and NodesApp navigation. No history storage, graph contract, serialization, collaboration, or production UI code is changed. The app.rs change only registers a test module.

## Independent headless fixtures

Run `cargo test --locked --bin NODES undo_operation_boundary_tests -- --nocapture`.

- A six-operation sequence: add node, replace input wire, disconnect another input, multi-node movement over multiple frames, continuous value edit including signed zero, delete a selected node and its incident wire. Explicit node IDs, positions, wire maps, parameter bits and next_id expectations are independent of Undo/Redo. Compare validated, exact serialized in-memory snapshots at each step in both directions. Assert six Undo and six Redo steps, exhausted endpoints, and cleanup of stale selected IDs and pending connections. The test drives existing app navigation and edit tracking, but applies graph edits at the document mutation boundary rather than injecting mouse events.
- A second fixture checks cycle rejection, an unchanged parameter, a drag returned to its origin, redo preservation, and a distinct post-Undo edit with ID reuse. It verifies the old redo branch cannot reappear.

## Native Windows/Linux UI acceptance (not run here)

1. Create a fresh project containing two Number nodes and one Add node. Connect the two Number nodes to separate Add inputs. Save a disposable baseline.
2. Add a third Number, replace Add's first connection with it, then disconnect the second input. Perform each operation separately. Save or inspect each state. Verify exact source/input identities and other connections.
3. Select two Number nodes, drag them together through several intermediate positions and release. Verify both positions and relative spacing; the unselected nodes must not move. Change the third Number through several slider values in one continuous gesture and release.
4. Delete the third Number. Verify the incident wire is removed. Undo six times (Ctrl+Z or Edit menu) and Redo six times (Ctrl+Y or Edit menu), comparing each completed operation against its recorded state. Each drag/value gesture must occupy one step. Exhausted navigation must leave the document unchanged.
5. Undo deletion, try a rejected self-connection or a drag returned to its original coordinates; redo should remain available. Undo again and make a different completed edit; redo must become unavailable. Inspect retained selection and verify no stale wire drag remains.
6. Separately reproduce navigation during an unfinished drag or an edit in the same frame as Undo. These known risks are assigned to #1211 and #919 respectively; do not duplicate their fixes here.

## Coordination and limits

- #1211 owns pre-navigation pending gestures and typed-port snapshots; #919 owns same-frame changes after restoration; #951 owns history representation; #908 owns bulk parameter handling. Do not merge competing changes without reconciling those PRs.
- This fixture covers the legacy desktop graph (one source ID per input), not the experimental typed PortSession or actual multi-output UI. Native keyboard focus, real mouse drags, persisted saves, evaluation results, and concurrent editing are not established by this test.
- Existing Check workflow (.github/workflows/windows.yml) runs all targets on Linux and Windows, including the NODES binary tests. On pull_request the workflow normally builds GitHub's generated merge SHA; confirm its parents and PR head SHA, rather than treating an unrelated run as verification.
- This environment has no cargo/rustc/rustfmt and direct Git checkout fails DNS resolution. Build, formatting, Clippy, and test execution require CI. Keep Draft until successful verification of the actual revision; do not merge.
