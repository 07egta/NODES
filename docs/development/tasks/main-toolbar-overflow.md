# Main toolbar compact-width audit

Base main: `54b8034b38e25038460ccc14e0ae30952ddf6565`.

## Scope

Only the presentation of the main toolbar in `src/app.rs`, its standalone width budget in `src/app/toolbar_layout.rs`, and this verification note. Existing command dispatch, keyboard shortcut handlers, docking, persistence formats, `melt::tool_button` icon drawing and hover tooltip strings are reused. The existing menus keep the same items and handlers whether inline or nested in `その他 ▾`.

The toolbar now uses **one** egui horizontal row rather than independent left/right overlays. `ファイル` remains directly accessible. In order of preference, add-node and save remain direct, then open/export/fit/diagnostics/3D/library/map/grid, while lower-priority actions move to overflow. Buttons use the existing icons and hover tooltips; overflow has a readable Japanese label.

## Deterministic fixtures

`src/app/toolbar_layout.rs` tests width budgets at 180, 240, 320, 480, 768, 900, 1100 and 1600 logical points, all integral widths 180..1800, growth monotonicity and non-finite input. The estimate reserves fixed conservative Japanese menu widths and padding. These are **logic fixtures**, not pixel-perfect screen captures, font measurements or a proof that every theme/DPI fits.

Check specifically that the overflow popover stays within the work area at 320 and 480 logical points and exposes the original Edit/View/Help nested menus, including view focus mode, theme, line focus, settings and diagnostics. Confirm the menu closes on activation. At widths below 180 logical points, clipping may occur and is intentionally not claimed supported.

## Native matrix (manual, NOT covered by width model)

- Windows 11: 320 / 480 / 768 / 1100 / 1600 logical pt; OS scaling 100% / 125% / 150% / 200%; light/dark/Melt themes.
- Resize rapidly across each threshold; open the overflow next to the right edge; keyboard focus; hover icon tooltips and screen-reader names.
- Verify **New/Open/Save/Save As/Export**, Add node, Undo/Redo, Copy/Paste, focus mode, 3D/library toggles, grid persistence, minimap, Fit, diagnostics, theme, Help from both inline and overflow.
- Test long Japanese and English project names and tooltips, and check the cursor/toolbar content never overlays another action. Project name remains editable directly on wide toolbars; on compact widths it is editable from the File menu.
- Compare main and this branch. Do not merge before screenshot review and exact-head Check passes.

The dedicated `.github/workflows/toolbar-overflow.yml` checks out and verifies the exact pull-request head SHA before formatting checks and isolated toolbar fixture tests. The existing `.github/workflows/windows.yml` Check also runs on Draft pull requests, running fmt, compile, Clippy and Rust tests. Record the PR head SHA, not only the synthetic PR merge checkout SHA. CI cannot substitute for native Windows screenshot, IME, mixed DPI and tooltip verification.
