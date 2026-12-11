# Canvas value-lock visibility (display only)

Base: `54b8034b38e25038460ccc14e0ae30952ddf6565` (main, 2026-12-08).

## State and scope

The current `Node::baked: Option<Baked>` represents **a fixed output value**, not a
position lock and not edit permissions. The existing right-click actions
`値として固定` and `固定を解除` are unchanged.

- A fixed (baked) card has a shape-based, theme-ink padlock in its header.
  Nonfixed cards do not have a padlock; both states have explicit text on hover.
- The canvas footer gives the selected live nodes' aggregate state:
  all fixed, all unfixed or mixed. A stale selection id is ignored.
- Theme values are reused (`theme::ink()`) in dark, light and accessible modes;
  no private palette or saved setting is added.
- The glyph is a painter-only shape without `ui.interact`: it does not consume
  clicks, hit targets, selection, drag or keyboard actions. Existing preview and
  help targets remain in place; card dimensions/port geometry are unchanged.
- No position/layout lock indicator is invented. Competing layout-lock drafts
  #1582/#1584/#1585 have distinct session-only semantics and have not been merged.

## Automated fixture

`cargo test --locked --bin NODES lock_visual::tests`

| Fixture | Expected result |
|---|---|
| Fixed and unfixed labels | Explicit different Japanese names, fixed value is movable |
| Empty and stale selection | No aggregate indicator |
| Multiple live nodes, all unfixed | `すべて値は未固定` |
| Multiple live nodes, all fixed | `すべて値を固定中` |
| Multiple live nodes, mixed | `固定・未固定が混在` |
| Read-only selection query | Graph object remains identical |
| Dark, Light, Melt, OLED, high contrast | Fixed card paints extra glyph; unfixed does not |

The fixture renders an egui shape in a headless context. It does **not**
establish real-monitor contrast, pixel-perfect glyph placement, keyboard
screen-reader output or native Windows performance. Manual confirmation:
place fixed/unfixed nodes next to each other, select both, check the footer,
switch dark/light, hover each header, zoom between normal/header/overview,
and confirm header help/preview actions still work. Verify no extra
interactable hit region appears. Confirm the lock never implies movement
restriction.

## Scope and coordination

Touched: `src/canvas.rs`, `src/main.rs`, `src/lock_visual.rs` and
this document. No graph model, persistence codec, permissions, align/grid,
group editing or lock semantics have been changed. Cross-check #1115
(which independently adds header status flags) and other concurrent canvas
UI PRs before merging. This PR is a Draft and must not be automatically merged.

Run exact-head Check CI (Linux formatting, check, Clippy and tests; Windows
tests/build) before approval. CI status is only evidence after the workflow
has actually completed against the candidate SHA.
