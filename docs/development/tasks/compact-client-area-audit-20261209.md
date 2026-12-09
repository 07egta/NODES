# Compact client-area acceptance audit (2026-12-09)

## Baseline and scope

- Start main: `ce63f51c848f4d91eea199396165a292f2e11f2d`, merge #1839.
- Native minimum in `src/startup.rs`: 800 x 540 logical points. Standard
  startup is 1200 x 720; compact startup is 900 x 600.
- Fixed native scale 1.0 and application zoom 1.0 throughout. Dimensions
  are **client area** points, not monitor resolution or Windows work area.
- Existing implementations only. No changes to UI framework, renderer,
  panel policies, file handling, project persistence, or DPI handling.

## Screen fixture

Use the same context for 1200 x 720 -> 800 x 540 -> 1024 x 600 ->
1366 x 768 -> 800 x 540. A fresh context per scenario avoids stale
cross-scenario modal focus. Settle each size with three egui frames.
Check actual painted text bounding rectangles against both the screen and
the shape's clip rectangle; use pointer press/release on the painted text
for picker actions and safe dialog dismissal. These are headless
RawInput checks, not screenshots or native OS mouse events.

| Case | Intended acceptance |
| --- | --- |
| Open/Save/STL picker | Title, filename, close, cancel, primary action remain visible after resize; primary or cancel at 800 x 540 returns expected event; picker does not write files |
| Unsaved changes | All three choices visible; Back keeps dirty graph and original bytes |
| Recovery, 12 long filenames | First open choice and Skip visible; Skip retains recovery files and graph |
| Panels | Actual current-main library/right-panel drawing with top/status bars; remaining central area >=120 points, positive height; 3D and inspector label visible; requested panels preserved across shrink/regrow; library-only state at minimum size |

The 120-point central width is a conservative **fixture acceptance
threshold**, not a published product guarantee. The panel fixture does not
simulate a pointer resize handle, toolbar menu selection, or inspector
checkbox activation; the final library-only state is injected deliberately.
No end-to-end CAD action or native Windows acceptance is inferred from this.

## Coordination / existing work

- #1843 integrates compact toolbar/sidebar layout (also includes DPI).
  #1656 covers toolbar overflow and #1636 covers drag width and restoration.
  Do not implement competing production changes; the current-main panel
  fixture here is a baseline observation, not a proposed width algorithm.
- #1647 handles floating Values/Diagnostics/Control Panel/Help windows;
  #1641 handles context menus; #1669 handles viewport resize.
- #1587 checks high-DPI pointer conversion and file-dialog hit positions;
  its screen has a different DPI/physical-size matrix. This audit holds
  scale fixed and tests client-area shrink and regrow.
- #1915 checks Save As naming and overwrite semantics, not this dimension
  sequence. #1830 and #1666 cover departure/confirmation behavior.
- Main already has G-code scroll-to-estimate/save tests in
  `src/gcode_ui.rs`. Do not duplicate those in this change.
- #1843, #1647, #1669 were still unmerged at baseline inspection. Their
  tests are not evidence that the fixes exist on main.

## Source observations / native manual fixture

Main's `visible_panels` hides the library temporarily below 850 points
when both library and 3D are requested. At that size, verify that the
existing View menu can turn off 3D, reveal the library, and restore both
when enlarged. Check the two sidebar drag handles at wide and minimum
sizes, with the graph remaining visible. The main topbar uses separately
overlaid left/right layouts, so visually inspect overlaps rather than
assuming that a painted label proves hit-target access. The inspector is
below the 3D preview; verify the existing detail checkbox and its
collapsing sections at the short height.

At 100% Windows display scale and 100% application zoom, for each client
size above, record actual inner size, startup mode, screen capture,
reachable action and observed result (pass/fail/not tested). Run:

- File menu: new, open, save as, STL export, cancel, overwrite review
  (use disposable fixtures; no production project).
- Library search, panel hide/show and drag, inspector collapse/expand,
  3D and focus mode, then restore the normal layout.
- Command palette, help/shortcuts, example chooser, values, diagnostics,
  control panel, mesh export details and split overwrite review.
- G-code estimate/save scroll route (no printer or physical output).
- Recovery and unsaved confirmation (Back/Skip must retain files).

Do not assert native usability for a clipped control or substitute
keyboard shortcuts for an unverified pointer route. Record any native
failure with client size and exact commit, and coordinate with the
existing owning Draft rather than duplicate its implementation.

## Reproduction and limits

```
cargo fmt --all -- --check
cargo test --locked --bin NODES compact_screen_tests -- --nocapture
```

The dedicated workflow checks out the exact PR head on Windows and Linux
and verifies the SHA before running these commands. The standard Check
workflow is unchanged and may use a synthetic merge checkout. Local
Cargo/rustfmt and native Windows desktop were unavailable during authoring;
CI and physical GUI success are not asserted. Keep Draft until evidence is
reviewed. No main merge or auto-merge.
