# GUI state identification — scoped accessibility audit

Base main: `ce63f51c848f4d91eea199396165a292f2e11f2d`. Draft only; do not merge.

## Audit of existing main and active PRs

| Surface | Existing cue / gap at base | Decision |
| --- | --- | --- |
| Canvas cards | Selected border is wider; ordinary card footer shows disabled, upstream error or `!`; reroute and compact/zoom cases need more review | #1115, #1654 own status badges; #1007 owns invalid connection cues. Do not duplicate. |
| Main status bar / inspector | Calculation failure, updating, disabled node, and corrective text already visible | #1014 owns toolbar focus/selection; no changes here. |
| Toast | Success/error fill and foreground vary, message itself may be ambiguous | #1653 owns toast lifecycle and severity; review its final presentation separately. |
| Mesh export | Same dot for severity rows | #1748 already owns explicit severity/source labels. |
| Diagnostics | Text for failed inputs and diagnostic detail | #858 owns problem-list severity. |
| 3D preview | Selected points/segments differ in size/width; triangle selection and selection modes need visual verification | Renderer and selection mode work remain separate; no claims of full non-color accessibility. |
| File picker | Selected file row had only button styling; errors and limited listing had message text but no explicit state name; empty filename disabled action without visible reason | This patch adds text to each state without changing the underlying predicates. |
| Themes / focus | #1652, #1014, #1663 are existing theme and focus work | No palette, contrast or focus refactoring. |

Related actual file-list/patch checks: #1323 (keyboard focus/row IDs), #1915 (save naming/overwrite-cancel tests), #1885 (export filename and overwrite validation), #1908 (import task validation). This patch changes presentation only. #1323 and #1885 edit adjacent picker code; preserve their row IDs/focus and export validation when integrating. No dependencies on those drafts. No changes to them.

## Acceptance matrix

| State | Visual cue independent of hue |
| --- | --- |
| Error | Prefix `エラー:` plus existing message; no change to error priority. |
| Warning | Prefix `警告:` plus existing limited-list explanation; error continues to take precedence. |
| Unavailable action | Existing disabled button, with `（入力待ち）` appended when the filename is empty/whitespace. No change to enabled predicate or submission/validation. |
| Selected file | Bold `選択中:` prefix on selected file row; existing selected flag retained; folder marker unchanged. |
| Normal | No severity or selection prefix; enabled action retains its existing text. |
| Overwrite confirmation | Existing explicit Japanese confirmation text; unchanged. |

The headless egui fixture reads text from actual paint shapes without comparing colors, with light and dark egui visuals. It exercises the existing empty filename validator, simulates the bounded-list flag, and changes the selected file using the existing picker selection method; verifies mutually exclusive state cues, error precedence and file bytes unchanged. It does not simulate the directory scan limit itself (existing directory tests cover that) or prove readability on every display.

Run:
```sh
cargo fmt --all -- --check
cargo test --locked --bin NODES file_picker_non_color_state_cues
cargo test --locked --bin NODES directory_listing_tests
cargo clippy --locked --all-targets -- -D warnings
```

Manual Windows acceptance: open a folder with two matching files; compare empty/selected states, switch selection using keyboard/mouse, enter a nonexistent location, and use a directory exceeding the scan limit. Check warning/error text, selection cue and unavailable action without relying on color, at 100%, 150% and 200% DPI and with the OS grayscale filter. Verify long filenames, keyboard focus, narrow window clipping, Japanese font rendering and overwrite/cancel behavior. Repeat in supported themes. This manual run is pending; no screenshot or color-vision simulation is claimed.

## Validation status

At preparation time this environment lacks cargo/rustfmt and direct GitHub DNS; source was retrieved/edited via the GitHub connector. Exact candidate CI must be checked on the PR head, not inferred from any historical run. Keep Draft until CI and Windows checks are available. No changes to error management, selection mechanics, theme system, codecs, persistence, rendering, or dependencies.
