# GUI state identification: vase-mode G-code dialog

Scope: independent Draft; do not merge. Starting main: `ce63f51c848f4d91eea199396165a292f2e11f2d`.
This is a presentation-only increment, not an accessibility certification.

## Source audit / coordination

| Surface | Source / observation | Disposition |
| --- | --- | --- |
| File picker | Open Draft #2022 adds explicit error, warning, disabled and selected labels | Leave untouched |
| Node canvas | Open #1115 and #1654 own node flags and distinct diagnostic badges | Leave untouched |
| Mesh export | Open #1748 owns explicit severity and source selection | Leave untouched |
| Toolbar, theme and native UIA | #1014, #1652, #1486 own toolbar/theme/accessibility evidence | Leave untouched |
| Diagnostic report | `src/diagnostics_ui.rs` already shows explanatory failure text; #858 and #1867 cover problem list and remedies | Leave untouched |
| Sketch editor | `src/sketch_ui.rs` uses a colored selection stroke and text for DOF; #1142 modifies overlapping rendering/diagnostics | Not addressed; coordinate after #1142 |
| G-code vase mode | `src/gcode_ui.rs` had unlabeled red estimate errors, a caution without a severity prefix, a save gate signaled by disabled styling and a color-highlighted preset row | This PR |
| Document lifecycle | #1823 adds a separate `GcodeDialog::project_changed` method; no overlap with its hunk | Do not alter lifecycle |

The existing printer caution is unchanged in substance. Explicit Japanese prefixes
make warning, estimate error, save unavailability, and selected preset readable without
hue discrimination; existing color, widget roles, selection behavior and enable gate
are retained. The estimate generation, printer settings, file I/O and theme/error
management are untouched.

## Fixture

`cargo test --locked --bin nodes gcode_dialog_states_are_identifiable_from_painted_text`
(if the desktop target name differs, use `cargo test --locked --all-targets gcode_dialog_states_are_identifiable_from_painted_text`).

The test inspects visible/clipped real egui painted text, with dark and light egui
Visuals (not a full OS color-vision simulation), uses the existing Dialog test
harness, checks the selected preset text after a fixture-side setting change,
and exercises initial disabled save, a forced estimate failure, recovery with
the existing printable box, and successful save-request signaling. No file is
written; the dialog merely returns a boolean to its caller. Existing reachability
fixtures remain unchanged.

Manual follow-up on Windows: open the vase-mode dialog, inspect it in grayscale
or with OS color filters, open the preset dropdown and verify only the active item
has the selection prefix, change presets, check the save-unavailable message
before estimation, inspect an error and then recover. Check at narrow/short
window sizes and 100/150/200% scaling. This is not yet a native UIA, contrast-ratio
or color-vision-simulation test; no claim that every GUI state in NODES is covered.

Local Rust/Windows execution unavailable in this session; record exact head CI
status in the PR, not a previous commit's successful result.
