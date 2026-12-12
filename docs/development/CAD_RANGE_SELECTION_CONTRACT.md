# 通常CADの矩形選択 — fixture と統合待ち記録

**Blocked — independent CAD selection is not in the pinned main.** Draft only; do not merge or enable auto-merge. This change is a test-data/acceptance handoff, not a production implementation.

## 現行実装と担当

Starting main: `81d759c0149ca1969e0fa13d98c2c6f274322ab2`.

- [Issue #673](https://github.com/07egta/NODES/issues/673) defines left-to-right full containment, right-to-left crossing, different line styles, counts, Shift add and Ctrl subtract. Merged [#798](https://github.com/07egta/NODES/pull/798) implements this for **node preview**, not native CAD objects. The [user guide](../USER_GUIDE_JA.md#6-3d-プレビューと形状の診断) documents Alt + primary drag from empty background for that path.
- Pinned [viewport](https://github.com/07egta/NODES/blob/81d759c0149ca1969e0fa13d98c2c6f274322ab2/src/viewport.rs#L2808-L2877) uses the horizontal drag sign and returns a set of node IDs; [application](https://github.com/07egta/NODES/blob/81d759c0149ca1969e0fa13d98c2c6f274322ab2/src/app.rs#L1458-L1473) applies the set to `canvas.selected` after filtering live graph nodes. Existing [screen geometry tests](https://github.com/07egta/NODES/blob/81d759c0149ca1969e0fa13d98c2c6f274322ab2/src/viewport.rs#L3028-L3154) and [application fixture](https://github.com/07egta/NODES/blob/81d759c0149ca1969e0fa13d98c2c6f274322ab2/src/viewport_cache_tests.rs#L468) already cover node-preview behavior. Do not duplicate those tests or relabel nodes as CAD objects.
- [Project](https://github.com/07egta/NODES/blob/81d759c0149ca1969e0fa13d98c2c6f274322ab2/src/persistence.rs#L28-L43) has a graph but no independent CAD scene. [Workspace modes](https://github.com/07egta/NODES/blob/81d759c0149ca1969e0fa13d98c2c6f274322ab2/src/app.rs#L170-L185) have no ordinary-CAD mode. [#1128](https://github.com/07egta/NODES/pull/1128) is the unmerged workspace shell (its `cad_aux_view` still takes node box selections); [#1134](https://github.com/07egta/NODES/pull/1134) is the unmerged scene/ID foundation and explicitly leaves GUI display and selection unfinished. [#1471](https://github.com/07egta/NODES/pull/1471) owns persistent visibility and locks, not picking. [#1865](https://github.com/07egta/NODES/pull/1865) proposes eligibility filtering of ObjectIds, not a native picker. [#1485](https://github.com/07egta/NODES/pull/1485) explicitly excludes persistent CAD display/selection. [#1801](https://github.com/07egta/NODES/pull/1801) and [#1803](https://github.com/07egta/NODES/pull/1803) audit selection-set performance, not directional CAD marquee acceptance.
- Open [#1507](https://github.com/07egta/NODES/pull/1507) owns existing projected geometry boundary and release/input ownership changes; [#1844](https://github.com/07egta/NODES/pull/1844) owns node canvas marquee. Actual changed paths and relevant patches checked. Do not introduce alternative selection math, BVH, input capture, renderer, scene, persistence or selection-set implementation.

## Fixture

Data: [cad_range_selection_contract.json](../../tests/fixtures/cad_range_selection_contract.json). The coordinates are logical screen points, not model-space measurements or a .morph project. Aliases must be bound to real unique independent CAD ObjectIds at test setup. All objects must be visible, unlocked and eligible. The points and horizontal line segments make the expected results analytically unambiguous.

| Operation | Expected aliases (order irrelevant) |
| --- | --- |
| Left to right, either vertical direction | inside-point, inside-line, edge-point |
| Right to left, either vertical direction | above plus partial-line, through-line |
| Nonzero empty range, replace | empty |
| Empty range, add/subtract | original selection |
| Crossing add | union without duplicate IDs |
| Contains subtract | only matching existing IDs removed |

Boundary contact is intentionally included, matching the closed rectangle in the existing preview contract. The through-line has both endpoints outside but crosses the rectangle. Zero-size drags, clipping/occlusion, subobject selection, hit tolerance, hidden/locked objects and gesture cancellation have separate ownership or unconfirmed native contracts; do not define them here. Alt+drag is the current preview binding; use the actual integrated CAD gesture binding when it exists, rather than asserting a not-yet-defined shortcut.

## Integration acceptance (not executable on current main)

1. Integrate the ordinary-CAD workspace and independent scene with actual display, picking and selection-state ownership first. Recheck #1507 and #1865; reuse their compatible paths, not alternate math. If an independent range picker already exists at that point, attach this fixture to it.
2. Use an empty graph and six native objects, fixed orthographic view, and screen positions matching the fixture (or project equivalent world-space points through the existing camera). Ensure the viewport contains [40,40] through [450,400] with margin and that no UI intercepts the drag. Assert projection positions before executing cases. Do not implement a test-only fake picker or fabricate ObjectIds from NodeIds.
3. In the real CAD GUI test, reset selection per case, send actual press/move/release with the existing CAD gesture and modifiers, inspect frame sense/count when supported, and compare the emitted object hit set and actual final selection to the fixture. Assert graph/graph selection, geometry, history and persistent document unchanged. Assert that reversing just the y direction preserves results and reversing x changes the sense. Repeat with the same node graph still empty; in mixed mode separately verify that native selection does not alter the graph selection.
4. Windows mouse QA: repeat four directional cases and empty range, then add/subtract; check distinct frame styles and counts (per #673), and capture screenshots or video. No Windows QA has been performed here.
5. At the actual implementation head, run `cargo fmt --all -- --check`, `cargo check --all-targets --locked`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --all-targets --locked` and the existing Check workflow (Linux + Windows). Bind evidence to the PR head and tested checkout SHA; do not mark blocked fixture as passing because unrelated existing tests pass.

## Evidence / limitations

The authored JSON was serialized/parsed and independently checked against a small JavaScript oracle restricted to points and horizontal segments: 10/10 fixture expectations matched (direction, hit IDs, final set). This validates data consistency only. No native NODES/Rust test consumes this fixture yet, no app behavior was executed, and no geometry/selection code or CI configuration is changed. CI on this documentation/data-only candidate is separate from native acceptance. No product correctness, Windows GUI, or performance claim is made.
