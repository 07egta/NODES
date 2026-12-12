# Keyboard accessibility audit — file picker (2026-12-08 JST)

Base main: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`. Scope: file picker interaction and this handoff only.

## Source audit

- `src/app.rs` (base lines 1799–1950, 2061–2278, 4074–4370):
  global Tab still means add-node when keyboard input is not owned; existing
  Shift+Tab test leaves backward traversal to egui. File/Edit/View/Help use
  egui menu buttons and standard buttons/checkboxes. Actual native menu
  open, traversal, submenu and dismissal are unverified; do not change the
  global dispatch or rewrite the toolbar here.
- `src/melt.rs` already paints a distinct focused toolbar ring and has
  headless Tab/Enter tests. No second toolbar focus mechanism.
- `src/file_picker.rs` already focuses the filename, handles Enter/Escape
  and IME, and has file-row Space/Enter regression tests. The remaining
  local gaps: no saved launcher focus on close, no explicit safe initial
  focus on the overwrite view, positional listing IDs and frameless rows
  without an explicit focus ring/reveal.
- Existing Drafts #1013 (global shortcuts/focus guards), #1014 (responsive
  toolbar), #1151 (beginner accessibility), #1115 (canvas keyboard ports)
  own overlapping app/toolbar/canvas work. Actual app.rs patches reviewed.
  #952 and #1166 touch file_picker.rs only for task/extension handling and
  associated tests; preserve those changes during integration.

## Local implementation

- Save the previous egui focus ID once before rendering the picker. Restore
  it after Cancel, Escape/backdrop or a chosen path only when this is the
  top modal. A disappeared launcher is left to egui's normal stale-ID
  handling; no arbitrary fallback or global key interception is introduced.
- On transition to the overwrite view, initially focus the non-destructive
  Back button, not Overwrite. Existing Back returns focus to the filename.
  Existing Esc and selection/overwrite decisions remain unchanged.
- Scope list widget IDs by actual PathBuf, draw a theme selection-color
  two-point inset focus ring, and scroll a clipped focused row into view.
  Existing click, double-click, Space, Enter and file selection behavior
  remain unchanged. No directory enumeration or path validation change.

## Independent headless tests

Three new tests in the actual picker module use egui RawInput and temporary
directories: cancel/accept and return to the same live launcher, overwrite
Back with Enter and original bytes preserved, and stable focused file
identity with explicit ring after insertion before the focused entry.
Existing toolbar and file picker tests remain; no test is claimed passing
until executed. These do not drive the entire NodesApp update loop.

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --bin NODES keyboard_picker_restores_launcher_after_cancel_and_accept
cargo test --locked --bin NODES keyboard_overwrite_starts_on_back_and_returns_to_filename
cargo test --locked --bin NODES keyboard_file_row_focus_survives_insertion_and_draws_a_ring
cargo test --all-targets --locked
```

## Native Windows acceptance (NOT RUN)

Use a disposable directory and a copy of a project. Disconnect the mouse
after starting. Record build SHA, Windows version, theme, display scale,
and pass/fail per step; repeat with both Japanese IME off and on (existing
IME owner handles composition, no changes here).

| Case | Keyboard procedure | Expected |
| --- | --- | --- |
| Toolbar | Tab and Shift+Tab through tools; Enter on Open | Visible focus; no duplicate action or unintended palette |
| Menus | Tab/Shift+Tab to File/Edit/View/Help; Enter/Space; Tab and arrows where supported; Esc; repeat for submenu | Can reach enabled commands; disabled commands not activated; close returns to a live control; record failures rather than invent shortcuts |
| Picker | Open; Shift+Tab to list; Tab through long listing; Space then Enter on a file | Current row visible; selected path matches the displayed name; no duplicate submission |
| Refresh | Focus a file; add an earlier-sorting filename externally; refresh; traverse again | Focus must not silently shift to an unrelated path |
| Return | Launch from focused toolbar; Esc, then repeat and accept a disposable file | Launcher regains focus when still present; no accidental graph operation |
| Overwrite | Save as existing file; Enter to reach confirmation; press Enter again after release; select Overwrite only deliberately | Back selected first, no unexpected overwrite; filename focus restored on Back |
| Other dialogs | Help, shortcuts, template selection, recovery and unsaved changes; enter/exit without mouse | Record unreachable buttons, trapped focus or missing return; separate owners to address |
| Reserved | Tab from unfocused canvas, existing Ctrl+K, wiring, Undo/Redo, IME conversion | Existing behavior preserved; no new shortcut assignment |

## Limits / CI

Local cargo/rustc/rustfmt unavailable; direct GitHub clone failed DNS.
No local compilation, formatting, Clippy, test execution or Windows
desktop verification. The existing Check workflow on develop/** can
verify a push head; pull_request may use a synthetic merge checkout.
Record exact head and event-specific runs in PR conversation, not a
different SHA. Do not merge before exact CI and native acceptance.
Menu traversal, closed/disappeared menu-entry fallback, external picker
replacement and modal chains are not solved by the local picker change.
No changes to IME processing, wire gestures, Undo/Redo, search, global
shortcut meanings, geometry, project formats or theme definitions.
