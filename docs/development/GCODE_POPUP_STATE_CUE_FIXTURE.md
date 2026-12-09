# G-code popup state cues: interaction follow-up

Stacked on Draft #2062 at `67ace68371c0e1335600e490f0dc671a65c13792` (start main `ce63f51c848f4d91eea199396165a292f2e11f2d`). This is not a second implementation of the parent. It adds only a focused fixture to the existing test module; the parent's production labels and existing failure/recovery fixture remain unchanged.

## Independent coverage

The parent tests the closed machine combo after directly assigning a preset. This follow-up instead opens the real egui combo using the existing pointer-event fixture, checks the selected row's text separately from the identical closed combo label, chooses another row, verifies the preset and bed dimensions, and verifies that the formerly valid estimate is invalidated. Save remains unavailable and cannot close the dialog. Reopening the combo must identify the new selected row, not the old one. It repeats the operation for all five actual configured themes.

```sh
cargo test --locked --bin NODES gcode_popup_selection_cue_and_estimate_invalidation_all_themes -- --nocapture
cargo fmt --all -- --check
```

The test counts fully clipped-in painter text bounds, not pixels or screenshot colors. This is headless egui interaction; native Windows DPI, real OS color filters, screen-reader output and visual legibility remain unmeasured. Local cargo/rustfmt unavailable and GitHub direct DNS failed. Check the exact child head CI separately; parent success is not child success. No device access, file writes, or printing.

The initial independent implementation was committed before the simultaneous #2062 became visible. It was deliberately not submitted as another competing PR. This stacked fixture leaves #2062 and main unchanged. Do not merge into parent or main until the owner reconciles and verifies both candidates.
