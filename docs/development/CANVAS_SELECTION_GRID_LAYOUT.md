# Selection layout and session locks

Baseline: `29305e2b9b9015ac1143966cab004438eed03623`.
Companion to #891 (bounded edge/center/distribution and snap arithmetic); this increment does not copy its changes. #891 head `eb7ed3c6be46c2f6de3fab6350e666e577644ac0` is 202 main commits behind; keep the new PR independent and reconcile with #891 when integrated. #1132 owns configurable drag snap; #1194 owns visibility caching. No graph schema, evaluator, history infrastructure, canvas virtualization, or CI workflow changes.

## Contract

- Menu "整列ほか" counts live movable, selected locked, and total live locked cards. Lock/unlock affects only explicit arrangement commands, not value freezing, dragging, deletion, snapping on drag, or file persistence.
- Left/right/top/bottom/centers and equal edge gaps delegate to the existing canvas operations with the live unlocked selection. Stale IDs and locks do not influence anchors. Minimum movable count: two for align/grid, three for distribute.
- Grid uses world coordinates, 24-unit lattice, ceil(sqrt(n)) columns, row-major order by original Y/X/ID; pitch on each axis is the largest visible card extent plus at least 24 units, rounded upward to the lattice. Nearest lattice anchor from minimum selected coordinates, shifted as a whole to fit the allowed origin range. Nonfinite/impossible layouts are no-ops. Unselected and locked cards are not moved; the grid is not an obstacle-avoidance or automatic wire-routing algorithm and may overlap cards outside the movable selection.
- Whole-graph auto-arrange is disabled while any live arrangement lock exists because the old global algorithm cannot respect obstacles.
- Locks are intentionally transient; graph snapshot replacement (including Undo/Redo and project open) clears them to avoid ID reuse. Positions participate in existing project history. Lock toggles themselves are not project edits.
- Explicit arrangement does not depend on zoom, pan or whether drag snapping is enabled. All tests exercise the actual canvas command entry point, not a duplicate geometry implementation.

## Reproduction

1. Open a new project and add a Number card, Reroute, and a second Number. Connect the first Number to Reroute. Add a distant fourth card.
2. Select the fourth card and choose 整列ほか → 選択：整列をロック. Shift-select the original three (the fourth may remain selected). The menu should report 3 movable and 1 selected lock.
3. Run left/right/top/bottom/center and horizontal/vertical equal gaps. Verify card edges (not just origins), unchanged locked position, unchanged wire and node values. Repeat at 25%, 100%, and 200% canvas zoom.
4. Run 選択：格子状に配置; verify cell origins on a 24-unit grid, no overlap among the moved cards, unchanged locked card and camera. Whole-graph auto-arrange must be disabled.
5. Undo and redo position edits; verify position recovery and that session locks clear on snapshot replacement. Relock explicitly if needed. Unlock all and verify whole-graph auto-arrange re-enables.
6. Run `cargo test --locked --bin NODES canvas::selection_grid_tests`, `cargo fmt --all -- --check`, `cargo clippy --all-targets --locked -- -D warnings`. Existing Check runs on pull_request for Linux/Windows. Record head SHA, run URL, job status and actual physical GUI observations separately.

Six native tests: six exact alignment commands at three zooms; two distributions at three zooms; mixed grid and idempotence; coordinate-limit grid with storage-order reversal; insufficient selection/global lock; existing history round trip. No physical Windows GUI or local Rust compilation claimed. CI status must be checked at the exact submitted head.
