# Shelf empty-canvas drop validation — 2026-12-08

Base main commit: `54b8034b38e25038460ccc14e0ae30952ddf6565`

## Scope
- Shelf drag releases are buffered until the center canvas has updated `last_rect`, zoom and pan for the current UI frame.
- Existing graph `add` path is used as-is. No changes to node registry, wire insertion, graph API, or canvas camera logic.
- A release on an existing card (including its hit margin), outside the canvas or over the displayed minimap does nothing.
- Escape, lost pointer/window focus, invalid geometry, and stale pending releases do not add nodes.
- Events use egui *logical points*; physical DPI is handled before input reaches the UI.

## Automated fixtures
- `zoom_pan_and_logical_dpi_are_mapped_to_world`: four zoom/pan combinations plus simulated 150% physical-to-logical input.
- `outside_node_minimap_and_invalid_camera_reject_drop`: outside, nonfinite, card, minimap, invalid zoom.
- `shelf_drop_cancellation_and_invalid_release_fixture`: normal release, outside, Escape, lost pointer, unfocused window.
- `shelf_drop_is_one_shot_even_after_second_click`: one release creates at most one placement event.
- `prior_drag_uses_first_primary_release_in_a_batched_frame`: preserves first-release semantics.

## Exact-head CI
`.github/workflows/shelf-empty-drop.yml` checks out `github.event.pull_request.head.sha` instead of the synthetic PR merge commit, asserts it, then runs formatting and focused fixtures. The existing Check workflow provides broader coverage. Inspect the run's checked-out SHA and outcome before marking verified.

## Remaining manual checks
Windows at 100%, 125%, 150% and 200% display scaling; actual pointer capture while leaving the app; workspaces with large graphs and overlapping UI; undo/history tracking and app interaction. Headless fixture results alone cannot assert physical Windows behavior. Keep Draft, do not merge.
