# G-code dialog: state identification without color

Draft-only localized UI improvement. Start main: `ce63f51c848f4d91eea199396165a292f2e11f2d`.

## Main GUI audit and coordination

| Surface | Main observation / existing ownership |
| --- | --- |
| Node canvas | Error/selection outlines and disabled fill need independent cues. Existing #1654 and #1115 own diagnostic badges/status flags; #1151 owns port shapes. Do not duplicate. |
| Toolbar / theme | #1014, #1652 and #1662 own focus, contrast and Undo/Redo presentation. |
| Toasts / file picker | #1653 and #2022 own these state cues. |
| Mesh export | #1748 owns explicit severity and source selection. |
| Diagnostics | #858, #1867 and #1872 own filtering and actionable error details. Current summary already displays failed, disabled and unevaluated counts as words. |
| G-code vase export | Previously warning content had no explicit severity prefix, error string used the error color, save unavailability relied on disabled styling, and the preset popup relied on selected styling. This increment owns those specific labels. |

Changed-file lists of the above relevant PRs and #949/#1208/#1888/#1896/#1892/#2031 were inspected. #1823 and #1825 also touch gcode_ui.rs but only add a document-reset method near the top of the impl; preserve that method when integrating. No changes to their branches. No theme, diagnostic management, preset values, geometry, file writer, save predicate or other production behavior changed.

## Acceptance fixture

| State | Expected visible text and behavior |
| --- | --- |
| Warning | Existing unverified-print notice begins with `警告:`; notice remains a warning, not a claim of validated printing. |
| Error | Existing error message begins with `エラー:`, including the original reason. |
| Disabled (estimate absent) | `保存不可:` with instructions to calculate the estimate; Save stays disabled. |
| Disabled (estimate failed) | `保存不可: 見積もりが失敗しました。`; Save stays disabled. |
| Selected preset | Closed combo is labeled `選択中の機種`; selected popup row begins with `選択中:`. Other rows retain original names. |
| Recovered | Valid estimate restores existing Save behavior without stale failure message. |

The two dedicated tests use the existing headless egui dialog, real painter text/clip bounds and pointer press/release, not just a duplicate string oracle. The first runs all five existing themes and verifies disabled clicks do not request Save, error and recovery; the second opens the preset popup, checks selected text, changes the machine and verifies its existing bed-size update and new selected row. The existing three compact-height estimate/save fixtures are retained. No files are written and no printer is contacted.

```sh
cargo test --locked --bin NODES gcode_state_cues_are_painted_in_every_theme -- --nocapture
cargo test --locked --bin NODES gcode_preset_selection_has_explicit_row_cue -- --nocapture
cargo test --locked --bin NODES gcode_ui::tests -- --nocapture
cargo fmt --all -- --check
```

## Native Windows acceptance (not yet performed)

- Run actual NODES on Windows with grayscale/color filters (protan/deutan/tritan where available); check all five themes, 100/150/200% scale and a compact screen.
- Open the G-code dialog. Check the warning and current machine without relying on hue; open the combo and choose another machine.
- Verify initial Save unavailable, invalid input estimate error/disabled explanation, and a successful estimate removing that explanation. Change settings and check Save becomes unavailable again.
- Confirm wrapping/scrolling at compact heights; do not send G-code to a printer. Document build SHA, theme, scale, screenshots and observed results separately.

The headless fixture checks text cues and pointer behavior; it is not proof of grayscale legibility, contrast ratios, screen reader accessibility or all-GUI WCAG conformance. Local cargo/rustfmt unavailable, direct GitHub DNS failed and no native Windows GUI is present. Exact-head CI is recorded in the Draft PR rather than embedding its own commit hash in this file. Do not merge before verification.
