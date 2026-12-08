# Canvas selection layout — grid and transient pins

Base: `29305e2b9b9015ac1143966cab004438eed03623`. Related #891 (edge/gap numerical bounds, already separate), #1132 (drag snap settings), #264. This change does not duplicate their algorithms. The menu's existing align and distribute methods are reused with the actual selected movable IDs. It adds a separate grid command, not a change to graph-wide automatic layout or drag snapping.

## Position fixture (world units)
Number = 218 × 98; Reroute = 34 × 26. Select A Number (13,25), B Reroute (420,27), C Number (55,222), and P Number (-321,-123). Pin P before multi-selecting; U Reroute (777,888) stays unselected. A → B's value wire remains unchanged.

| Command (reset fixture each time) | A | B | C |
| --- | --- | --- | --- |
| Grid | (24,24) | (288,24) | (24,168) |
| Left | (13,25) | (13,27) | (13,222) |
| Right | (236,25) | (420,27) | (236,222) |
| Horizontal center | (132,25) | (224,27) | (132,222) |
| Top | (13,25) | (420,25) | (55,25) |
| Bottom | (13,222) | (420,294) | (55,222) |
| Vertical center | (13,79.3333) | (420,115.3333) | (55,79.3333) |
| Horizontal gaps | (13,25) | (449,27) | (231,222) |
| Vertical gaps | (13,25) | (420,159.5) | (55,222) |

Grid order: original y, then x, then stable NodeId; columns = ceil(sqrt(count)); pitch = ceil(largest card dimension / 24) + 1 grid units on each axis. Origin is nearest lattice point to the movable selection's minimum x/y, shifted as a whole if needed to keep origins in the existing storage range. Does not pack around pinned or unselected cards; only movable cards are guaranteed not to overlap one another.

## Windows manual verification
1. Create two Number cards and a Reroute, plus two extra cards. Connect A to B. Select only P; menu 整列ほか → 選択を位置固定. Shift-select A/B/C while retaining P. Verify count and that only movable cards determine alignment/gap targets.
2. Run each selection command independently, undo or recreate/reset the fixture and re-pin P between operations. Compare positions (world coordinates, not screen pixels); confirm other axis, P, U, wire, input values and selection unchanged.
3. Repeat at 25%, 100%, 200%, 400% canvas zoom, also different pan. If UI zoom bounds prevent a value, test the nearest available zoom; native fixture covers all four values. Toggle existing 格子に吸着 and repeat explicit grid; command is independent of drag snapping.
4. Verify all pinned and insufficient live selections disable the relevant commands; full auto-arrange disabled while a live pin exists. Unpin only the selected pins or clear all pins to restore normal actions. Undo/Redo and replacement project clear pins to avoid reused IDs. Pins are not saved, do not disable evaluation, and do not stop manual drag or group drag.
5. Check undo and redo of grid positions through existing UI history and inspect screenshot on physical Windows. These manual steps are **not yet performed**. Fixed-output (baked) and off nodes are not position locks.

## Automated
`cargo test --locked --bin NODES canvas::selection_layout::tests`
`cargo fmt --all -- --check`
`cargo clippy --all-targets --locked -- -D warnings`

Existing Check workflow on PR/push (develop/**) performs formatting, checks and all-target Rust tests; use the workflow's exact head SHA and checkout SHA to distinguish push versus PR merge checkout. Local Rust/GUI unavailable in the connector environment. Parent #891 is separate and still Draft; its numerical bounds are not claimed by this increment.
