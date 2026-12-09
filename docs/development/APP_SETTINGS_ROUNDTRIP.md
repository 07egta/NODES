# Existing application settings restart contract

Base audited: `dac48aa80d8bcca6874aae5bbde51c106a82bd45`. Updated against `852119adf2f7ac651a8f53c85f3f101fd5e9b7c3` (53 new main commits; settings-related application APIs unchanged). Draft only; do not merge.

## Existing scope

- Normal launch uses one SettingsSnapshot; theme, application UI scale, canvas grid, wire focus, navigation preset, hover labels, adaptive recommendations, selected workspace and per-workspace panel visibility are persisted via the existing text file.
- Native window position, size and maximized state are not persisted in this main: startup.rs sets a fixed initial viewport size (1200 x 720, or 900 x 600 for compact mode), and Cargo.toml does not enable eframe persistence. Panel visibility is distinct from native window placement. #1592 owns the proposed Windows placement implementation; no change here.
- Invalid individual text values fall back to defaults; valid unrelated values still load. Unknown lines survive a valid write (existing writer may normalize line endings). Invalid UTF-8/unreadable settings are treated as empty on load, and a write refuses unreadable existing bytes. The existing ui_polish::tests::settings_write_preserves_unreadable_file_and_updates_related_keys covers the latter; #1202 owns warning/diagnostics changes and #870 owns explicit reset. No reimplementation.
- #1699/#1692 own empty profile first launch and sparse theme/workspace first write; #1718 owns tutorial dismissal; #1688 owns installer upgrade preservation; #1849 owns panel reset; #1855 owns wire visibility changes; #1657 owns new reduced-motion setting. This is an already-configured profile and existing-value contract only.

## Fixture

Run:
```sh
cargo test --locked --bin NODES app::app_settings_roundtrip_tests::configured_profile_roundtrip -- --exact --nocapture
cargo test --locked --bin NODES ui_polish::tests::settings_write_preserves_unreadable_file_and_updates_related_keys -- --exact
```

The first test uses four bounded test subprocesses and a unique temporary profile. It calls the actual normal-launch app constructor, real existing theme/grid/workspace/shelf actions, and the same disk writers used by navigation, hover, scale and wire UI controls. It checks edited settings after a new process, per-mode panel layout, unknown/malformed lines, duplicate-key replacement, malformed-value fallbacks and selective repair. It checks no-op persistence and that the app does not mark the project dirty. It does not mutate the host profile or perform native GUI clicks. It does not assert byte preservation after an intentional text update.

The dedicated Windows workflow runs both commands above and explicitly checks out and verifies the PR head SHA; ordinary Check may test a synthetic merge. Do not treat queued/skipped runs as passes. This is a headless app constructor and filesystem test, not evidence of native window movement, GPU rendering, or physical Windows restart acceptance. Manual acceptance: in a disposable profile launch normally, change supported settings, close gracefully, relaunch and compare controls; check both workspace layouts and unknown settings preservation. Native window placement is not a supported setting at this base.

No production source behavior, path, settings schema, Cargo dependency or project save format is changed. The sole app.rs change registers a test-only module.
