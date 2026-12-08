# Decorative UI motion fixtures (Draft PR #1657)

Target base: `54b8034b38e25038460ccc14e0ae30952ddf6565`

Scope: egui menus/panels/fades and Melt toolbar hover/selection transitions. Existing settings API: `SettingsSnapshot::get` and `save_setting_line`; the key is `reduced_motion=on|off`. No renderer, camera, evaluation, shortcuts, or saved graph changes.

| Fixture | Default/normal | Reduced Motion |
| --- | --- | --- |
| Old settings without key | 0.12-second egui animation | N/A (default disabled) |
| Explicit `off` or malformed key | 0.12 seconds | No |
| Explicit `on` | N/A | egui animation time 0.0 |
| Melt hover/selected transitions | 0.10/0.12 seconds | 0.0 seconds (immediate target) |
| Theme switching (Melt/Dark/Light/OLED/High Contrast) | keep 0.12 seconds | keep 0.0 seconds |
| Toolbar keyboard Tab/Enter | focus moves and Enter activates | identical actions |
| Disabled toolbar control | never activates | never activates |
| Theme-independent layout | 40-point interaction width | unchanged |

Executable inline Rust tests: `theme::tests::reduced_motion_fixture_all_themes_and_switches`, `ui_polish::tests::reduced_motion_settings_fixture_handles_legacy_and_invalid_values`, `melt::tests::reduced_motion_toolbar_has_same_click_and_focus_actions`.

CI: The repository's existing **Check** workflow runs `cargo fmt --all -- --check`, `cargo check --all-targets --locked`, `cargo clippy --all-targets --locked -- -D warnings`, and `cargo test --all-targets --locked` on pull_request. **Run conclusions must be read for the exact final PR head SHA**, not inferred from an earlier commit. Actual Windows on-screen transitions, OS Reduced Motion preference, and any third-party component animations remain unverified.

Overlap: Draft PR #1151 changes app/theme and introduces the same preference. Resolve duplicate controls when integrating. Keep this PR Draft, do not merge.
