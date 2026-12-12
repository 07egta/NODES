# Clean-profile first launch contract

Baseline main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. Windows-first, normal launch (no file or screenshot arguments). This is a test-only increment, not an onboarding or settings redesign.

| Existing behavior | Evidence in fixture |
| --- | --- |
| Profile absent | Separate child process with LOCALAPPDATA and XDG_DATA_HOME redirected to an exclusive temp directory; platform path asserted before construction |
| Japanese-first | Real egui frames contain ファイル, 編集 and はじめての形づくり. Embedded Japanese font configuration is in src/theme.rs; text shapes are not native glyph/screenshot proof |
| Theme / scale | Melt, actual egui panel style, scale 1.0, grid visible |
| Unit display | Actual status text mm / °; no new unit selector or numeric conversion is implied |
| Initial workspace | Easy, library hidden, workspace and inspector visible; actual demo is ねじれの花器 with Vase, Twist, Output |
| Default settings generation | Sparse persistence: constructor, idle frames and no-op preference actions must not create settings.txt. First actual theme change creates the parent/file with theme=light; workspace change preserves that key and adds workspace_mode=standard |
| Reload | A second independent process loads the exact persisted preferences; the demo remains unsaved and clean |

The fixture uses the production NodesApp constructor, update, theme and workspace preference methods, not duplicate parsing or fabricated default settings. It does not mutate the test harness's environment, and uses bounded child processes and exclusive scratch cleanup.

## Reproduction

```sh
cargo test --locked --bin NODES app::first_launch_tests::clean_profile_first_launch -- --exact --nocapture
```

The focused Windows workflow explicitly checks out the PR head and checks the SHA, unlike the ordinary merge-ref Check. No Windows GUI/GPU, real font rasterization or clean Windows 11 account is claimed by this egui headless fixture. For physical verification use a disposable fresh Windows 11 profile (never delete the real user settings): normal NODES.exe launch, inspect Japanese glyphs, Melt theme, demo, tutorial and mm / °; check settings.txt stays absent while idle, then change theme and workspace, close/reopen and inspect restored values. Do not use the screenshot option because it suppresses normal first-run behavior.

## Coordination

#1202: unreadable/invalid UTF-8 settings and startup warning; no production changes here. #870: explicit reset, native failure and packaged startup. #1180/#1182: startup performance. #1588: offline startup and graph save; #415: tutorial itself. This fixture concerns only clean normal initialization and sparse first write. Shared app.rs change is a test-only module declaration at EOF; no edits to the constructor or existing tests. No unmerged dependencies.
