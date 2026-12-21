# Fresh profile first-launch contract

Baseline: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. Scope: normal startup when no user settings exist, not corrupt/unreadable files, reset, install/upgrade, GPU recovery or a new onboarding flow.

## Expected behavior on main

- Japanese-first UI; bundled MorphletJP font configured by `theme::configure`; existing first-run card and Japanese diagnostic label.
- Melt theme, UI scale 1.0, beginner (かんたん) workspace; library hidden, 3D/workspace and inspector enabled, grid enabled.
- Unsaved demo consists of Vase → Twist → Output; Vase is selected; the UI status reads `mm / °`. There is no new global unit preference introduced here.
- Missing `%LOCALAPPDATA%\NODES\settings.txt` (Windows) or `$XDG_DATA_HOME/morphlet/settings.txt` is normal. Defaults are applied in memory, not eagerly written. First explicit setting action creates the file. Tutorial dismissal saves `tutorial=done`; changing workspace saves `workspace_mode=standard`, preserving the prior key. Unset theme still falls back to Melt on reopening.
- The test runs the actual application constructor and egui update in a separate test process with isolated environment, not the native Windows executable. A bounded child and file-content assertions prevent zero-test false success. No production API changes.

## Reproduce

```text
cargo test --locked --bin NODES app::first_launch_tests::fresh_profile_startup_contract -- --exact --nocapture
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
```

The existing Check workflow runs all targets on Linux and Windows. Report results for the PR head separately from merge-ref and baseline checks. Physical Windows 11 startup, visible Japanese glyph appearance, real DPI/font fallback and native window rendering are **not** validated by this fixture. For manual QA use a new Windows user or isolated LOCALAPPDATA, launch without arguments, verify the listed defaults and actual Japanese glyphs, dismiss the guide, reopen, and inspect only the isolated settings file. Do not delete an existing user profile.

## Coordination

#1202 covers unreadable/corrupt settings diagnostics and low-level first save; #870 covers reset/native startup failures, #1182 covers startup timing, #1588 covers offline launch, #1151 covers accessibility/onboarding changes, #1128 covers CAD workspace layout, #1657 covers reduced-motion settings. This fixture is the normal no-settings constructor/frame → explicit UI dismissal → reopen contract on main, not those implementations. No edits to settings, theme, renderer, persistence or workflows.
