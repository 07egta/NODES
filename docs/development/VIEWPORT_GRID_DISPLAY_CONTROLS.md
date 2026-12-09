# 3D viewport grid display controls

Pinned main: `7d44a8f736e82c39f534561ed6067e5a94395474`. Draft only. No main merge.

## Scope

- The preview header (including when details are closed) and existing view settings expose the same existing `show_grid` flag and a session-only orientation indicator flag. The existing command action still changes the same grid flag.
- The existing world floor spacing is automatic with zoom; the printer bed spacing is the existing fixed `BED_GRID_MM`. The UI reports the mode, not a new editable setting. No manual viewport interval exists on pinned main. Canvas grid spacing/snap are separate.
- XYZ means the existing lower-right orientation indicator. The colored X/Y floor lines remain part of the legacy world grid. Hiding the grid preserves the printer outline and build volume.
- Defaults preserve legacy display. No project schema, graph, evaluation, camera, grid mathematics, CPlane, or snapping changes. The orientation indicator is painted after projection; changing it does not invalidate projection/scene data.
- #1171 already owns CPlane/fixed interval/snap integration; #1935 owns its read-only cursor/snap status. Do not reimplement those on main. When reconciling #1171, retain its controls and distinguish visibility from snap eligibility (its current patch uses show_grid to gate candidate generation). #1671 owns axis indicator layout, not its visibility; keep its layout changes. #1880 owns the independent wireframe header toggle; reconcile adjacent header additions. #1090/#1170 own display styles. #1630/#1632/#1633 concern the node canvas.

## Fixtures and handoff

`cargo test --locked --bin NODES viewport_grid_` (new actual egui click and painter fixture, plus app header/command fixture). Also run the existing `grid_toggle_` tests for bed outline and ruling. The new fixtures check axis label presence, independent floor visibility, world point projection, camera/scene cache, serialized project, adopted mesh identity, selection, revision, undo/redo, and canvas snap enabled/disabled. They do not substitute for native Windows visuals.

Manual Windows: open a nonempty project, close details, toggle 3D grid and XYZ axis independently; open details and verify the same states; use the existing grid command; choose a printer and verify 10 mm fixed label and unchanged bed outline/build volume. Repeat with canvas snap off/on, light/dark and narrow panel; confirm that model, selection, saved project and canvas snap state do not change. Physical Windows not executed in this environment. CI must be checked on the exact candidate SHA.
