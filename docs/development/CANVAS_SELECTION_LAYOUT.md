# Selection canvas grid placement and layout locks

Base main: `29305e2b9b9015ac1143966cab004438eed03623`. This is a focused follow-up to [#891](https://github.com/07egta/NODES/pull/891), which owns bounded edge alignment, equal-gap distribution and drag snapping. This change calls those existing alignment/distribution APIs without replacing their arithmetic; #891 still needs integration to fix their pre-existing boundary cases. [#1132](https://github.com/07egta/NODES/pull/1132) owns configurable drag snapping; [#997](https://github.com/07egta/NODES/pull/997) owns captured gestures; [#1115](https://github.com/07egta/NODES/pull/1115) and [#1510](https://github.com/07egta/NODES/pull/1510) own compact/folded cards. Reconcile their card-size helper and shared UI hunks at integration. Do not change persistence, graph topology, evaluation, rendering/culling or History.

## Contract

- The layout menu counts actual selected live IDs minus layout-locked IDs. Alignment needs 2, distribution 3, grid 2. Existing left/top/right/bottom/centre and equal-gap actions use a filtered selection; original selection remains unchanged.
- Main has no node-position lock. The new **整列ロック** is a temporary exclusion from layout commands, not a persistent or general drag lock. It does not use evaluation-off or baked state. Explicit unlock is supported; all locks clear on graph/history snapshot restore (including Undo/Redo) to prevent reuse of an ID in a replacement project. Stale lock IDs are pruned on menu open. Global auto-arrange is disabled until all locks are cleared. Dragging and drag snap are unchanged.
- **選択：格子状に配置** sorts movable cards by original Y, then X, then ID; columns = ceil(sqrt(n)), fill row major. The origin is the nearest 24-world-unit lattice point to the selected minima. Each step is the largest visible card extent on its axis plus 24 units, rounded up to the lattice. Move the complete grid inside the permitted origin range, never clamp cells individually. Zoom/pan and drag snap setting do not affect layout. It is not an obstacle-avoidance solver: locked/unselected cards stay in place but may overlap the resulting selection.
- The fixed 24-unit placement lattice is distinct from configurable drag snap (#1132). No guarantee of folded-card sizes until reconciliation with #1115/#1510.
- Existing app edit tracking records actual position edits without a new History path. The session-only lock flag is not undoable/saved.

## Independent fixture

Number A (218×98) at (10,20); Reroute B (34×26) at (311,220); Add C (218×126) at (611,421). A is wired to C.a. Locked selected Number at (-200,-300); unselected Number at (45,55). Select A/B/C and the locked card, plus a stale ID in the programmatic fixture.

| Action | A | B | C |
|---|---|---|---|
| Left | (10,20) | (10,220) | (10,421) |
| Right | (611,20) | (795,220) | (611,421) |
| Horizontal centre | (280,20) | (372,220) | (280,421) |
| Top | (10,20) | (311,20) | (611,20) |
| Bottom | (10,449) | (311,521) | (611,421) |
| Vertical centre | (10,213) | (311,249) | (611,199) |
| Horizontal equal gap (174.5) | (10,20) | (402.5,220) | (611,421) |
| Vertical equal gap (138.5) | (10,20) | (311,256.5) | (611,421) |
| Grid | (0,24) | (264,24) | (0,192) |

All actions are separate from the same initial fixture. Unselected/locked nodes, wires and all non-position fields are compared against a cloned project with only the expected coordinates changed. Tests cover 25/100/200% zoom, nonzero pan, grid idempotence, both coordinate limits, ties with reversed storage order, stale selection, all/insufficient movable selection and reset of session locks.

## Reproduce

`cargo fmt --all -- --check`; `cargo clippy --all-targets --locked -- -D warnings`; `cargo test --locked --bin NODES canvas::selection_layout::tests`; `cargo test --all-targets --locked`.

Windows manual (not yet performed):
1. Make a Number, Reroute, Add, connect Number to Add A. Add two other Number cards. Select one of them, open 整列ほか → 選択を整列ロック.
2. Select the three movable cards plus the locked one (Ctrl/selection box per current UI). Run all eight alignment/distribution commands on the same initial positions; locked/unselected cards and connections must remain unchanged. Undo between cases; because Undo clears temporary locks, reapply the lock each time.
3. Run 選択：格子状に配置; check row/column lattice, non-overlap within movable cards, and repeat for idempotence. Repeat at 25/100/200% zoom and with nonzero pan.
4. Select only locked cards or one movable card plus locked cards: layout controls must be disabled; 2 movable cards enable alignment/grid but not distribution. Global auto-arrange is disabled while any live lock exists.
5. Unlock selection or clear all; confirm layout becomes available. Undo/Redo must restore node positions and preserve wires; lock state intentionally clears. Save/reopen and open another document; locks must not transfer. Drag a layout-locked card and confirm normal drag/snap is unaffected.

Local Rust toolchain and direct git network unavailable in the Chat environment. No local fmt, Clippy, Rust execution, Windows GUI, or performance measurements claimed. Exact-head push Check is expected for develop/**; PR Check evaluates the merge candidate. Keep Draft until both are reviewed; do not merge.
