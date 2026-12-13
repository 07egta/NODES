# Context-menu viewport placement (Draft)

Base main: `54b8034b38e25038460ccc14e0ae30952ddf6565`.

## Change

- Reuse egui 0.33.3 `Popup::context_menu`, `RectAlign::find_best_align`, and the existing constrained `Area`. No replacement layout or menu framework.
- Limit menu contents to `max(1, viewport logical width - 16)` logical points on all seven existing right-click menu categories (empty canvas, wire, node, input, output, group, note). This is presentation-only; all command/button logic and port disconnect calls are untouched.
- Register `src/canvas_menu_placement.rs` in the existing desktop binary; seven pure Rust fixtures cover four corners, submenu left/up flip, long Japanese width, narrow windows, secondary monitor negative coordinates, 100–250% DPI scales and normal anchor position.

The placement oracle calls the **existing** egui RectAlign algorithm and independently models the bounded final Area clamp. It is an arithmetic/unit fixture, not actual Windows multi-monitor verification; no claim that a too-tall popup scrolls. The direct `ui.set_max_width` constraint does not itself guarantee text wrapping for every widget.

## Review and native acceptance

- Open the canvas/menu from all four corners, including a partly offscreen node, input port, output port, wire midpoint, group, note and empty canvas. Verify menu commands remain clickable and no graph edges change unless explicitly disconnected.
- Open nested submenu on right/bottom edges: it must flip left/up within the host viewport and remain accessible. Submenu placement uses the egui native logic rather than custom coordinates.
- Use a long Japanese input/menu label on a compact window; test 420x320 and 180x140 logical points. If text does not wrap, record a residual readability issue instead of claiming fully resolved overflow.
- Move Windows application between monitors with left-of-primary negative desktop coordinates and different scale factors (100/125/150/200/250%). Resize while menu is open, verify in-window visibility. Verify Escape/secondary-click behavior.
- Run `cargo test --locked --bin NODES canvas_menu_placement::tests`; `cargo fmt --all -- --check`; `cargo clippy --all-targets --locked -- -D warnings`; `cargo test --all-targets --locked`.

## Evidence and handoff

Head as of source review: `6a4c77202d22bf6f899f638d7cdcea06841c03ec` (final current SHA must be confirmed via GitHub). The Check workflow runs on PR/push and verifies checkout SHA, Linux fmt/check/strict Clippy/tests, then Windows tests. An earlier Check attempt for `e7d16f66816f685ca1d8179558ae5a775df5d00b`, [48044428373](https://github.com/07egta/NODES/actions/runs/48044428373), was **cancelled** by concurrency; it is not a pass. No local cargo/rustc execution or physical Windows GUI verification performed. Keep this PR Draft and unmerged. Related endpoint/menu command PRs: #1444, #1577, #1606. Avoid logic overlap.

```nodes-coordination
{
  "version": 1,
  "mission": "Canvas context menu usability",
  "task": "context-menu-viewport-positioning-fixtures",
  "base_sha": "54b8034b38e25038460ccc14e0ae30952ddf6565",
  "priority": "P2",
  "state": "review",
  "issues": [],
  "depends_on": [],
  "scope": ["src/canvas.rs", "src/canvas_menu_placement.rs", "src/main.rs", "docs/development/tasks/context-menu-placement-dec08.md"],
  "checked_at": "2026-12-08T10:56:00Z",
  "verified_sha": null,
  "handoff": "7 placement fixtures authored; exact-head Check must complete green, Rust formatter/clippy/GUI and Windows DPI+multi-monitor pending. Keep Draft; no main merge."
}
```
