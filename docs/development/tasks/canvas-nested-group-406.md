# Canvas nested annotation groups (#406, partial)

Base main: `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd`. Owner: this independent canvas increment. No graph/evaluation/codec changes. #1115 covers keyboard wiring and status indicators; #1007 covers Shift continuous wiring; #1117 covers native PortGraph; #1118 covers persistence. Their remaining work is not claimed here. Actual canvas patches of #1115 and #1007 were reviewed; neither edits group_rect/draw_groups. Ctrl rewire is a separate gesture from #1007 Shift fan-out; the shared release/preview blocks need manual reconciliation.

## Contract
- Existing flat group membership is the persisted source of truth. Strict inclusion of live member IDs creates a visual hierarchy; equal sets and partial overlap are peers. A group may be inside multiple strict supersets; no exclusive parent is invented. No format migration. Deletion of members may change the derived hierarchy.
- Group bounds are expanded from inside out, with independent title bands; outer groups painted first. Legacy repeated IDs are deduplicated for layout and movement; missing IDs ignored. Header selection and drag use existing graph positions and undo mechanism. A group's context menu deletes only that group; Ctrl+Shift+U remains the existing all-intersecting-groups command.
- Membership masks are dense graph-index bitsets, not NodeId-indexed allocations. Bounded by existing group/node caps. No new dependencies. Worst case O(G² * ceil(N/64) + total group membership) per layout; no measured performance claim. Equal peer labels can overlap; explicit same-membership nesting and peer overlap avoidance remain out of scope.

## Ctrl input rewire
- Ctrl (without Shift) held when dragging starts on a connected input captures the original edge; releasing Ctrl afterward is allowed. Normal and reroute inputs share the same path. The original edge is retained throughout the drag. On release at a compatible unoccupied input, Graph::connect validates and commits the destination before Graph::disconnect removes the original. Occupied, invalid, stale, cancelled and empty drops preserve the old edge; dropping on the origin is a no-op. No wire-drop palette for a move.
- This is legacy single-source wiring; native ordered fan-in/port identity migration remains #1042 integration. No scheduler or graph data changes.

## Verification
Added two Ctrl rewire regression tests (atomic invalid/occupied/cycle/stale target, actual RawInput valid/empty drop and late move). Added nested layout tests (zoom, peer overlaps, duplicates/stale IDs, JSON roundtrip) and RawInput inner/outer drag tests (zoom, selection, no double movement, History checkpoint undo/redo). The latter tests History behavior, not end-to-end application EditTracker. Existing normal group gesture tests remain. Windows actual DPI and file save/read through the desktop, screenshot, performance, and exact-head Rust CI are pending. Local runtime has no cargo/rustc/rustfmt and direct GitHub DNS failed.

Commands: cargo fmt --all -- --check; cargo check --all-targets --locked; cargo clippy --all-targets --locked -- -D warnings; cargo test --all-targets --locked; cargo test --locked --bin NODES nested_group; cargo test --locked --bin NODES input_rewire; cargo test --locked --bin NODES ctrl_input_drag.

Remaining: Principal semantics (requires scheduler contract), collapsed-node persisted display metadata (coordinate with #1045), port-specific native canvas interaction (requires #1042/#1043/#1045/#1046), Windows/DPI test. Do not close the five issues or merge without exact-head checks and integration review.
