# 3D viewport grid header controls

Starting main: `7d44a8f736e82c39f534561ed6067e5a94395474`. Earlier #1937 pinned at `2dbfca9183621f5ceb716dca2e398c1912746673` is the owner of independent grid/floor XY/XYZ visibility and detailed controls. The initial independent implementation in this PR was withdrawn after the concurrent PR was found; this increment is stacked on #1937. Draft only; do not merge either branch.

## Scope

- Quick checkboxes in the preview header (including when details are closed) use #1937's existing `show_grid`, `show_floor_axes` and `show_orientation_axes` directly, not a second flag or painter. The detailed UI and command keep the same state.
- Existing world floor spacing is automatic with zoom; printer bed spacing is fixed `BED_GRID_MM`. The header reports the mode, not an editable setting. Manual interval is absent on pinned main and owned by #1171.
- XYZ means the lower-right orientation indicator. Colored X/Y floor lines follow #1937's separate checkbox and are suppressed when the world grid is hidden. The floor-axis checkbox is disabled in printer mode. Printer outline and volume remain visible.
- Relative to the parent, no rendering functions, detailed controls, graph, evaluator, camera, CPlane, persistence or snapping changes. #1671 owns axis layout, #1880 the wireframe header; reconcile adjacent header additions. #1090/#1170 own display styles. #1935 owns CPlane cursor/snap status. #1171 uses show_grid for snap eligibility in its current patch: separate these at integration and reverify. Do not duplicate those implementations.

## Fixtures and handoff

`cargo test --locked --bin NODES viewport_grid_header_preserves_geometry_and_canvas_snap` exercises actual app header pointer events, rendered XYZ labels, floor line counts, printer-disabled floor-axis toggle, both spacing modes, existing command, adopted mesh identity, serialized project, selection, camera, scene-cache work, revision/Undo/Redo and canvas snap on/off. Parent's `viewport_grid_and_orientation_controls_are_independent`, `viewport_display_controls_preserve_canvas_snap_and_project` and `floor_axes_toggle_preserves_ruling_and_printer_outline` plus existing `grid_toggle_` fixtures cover detailed UI and floor/bed geometry. All require native CI execution.

Manual Windows: open a nonempty project, close details, toggle 3D grid, floor XY and XYZ independently; open details and verify the same flags; invoke grid command; choose a printer and verify fixed 10 mm label and preserved outline/volume. Repeat snap on/off, light/dark and narrow panel. Physical Windows not executed. Check exact head CI and actual merge candidate after integrating parent; never infer success from the old independent candidate.
