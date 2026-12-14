# Undo/Redo display-only audit (2026-12-08)

Base main: `54b8034b38e25038460ccc14e0ae30952ddf6565`.

## Contract

- Both toolbar and Edit menu use the same read-only `History::can_undo/can_redo` state.
- Tooltips remain meaningful when disabled: a shortcut plus an explicit empty-history explanation.
- History stores `Project` snapshots, not operation descriptions. Display a generic action name and disclose that no operation name is recorded; never guess an action from a diff or an unrelated UI event.
- Derive the display from the current `History` on every render, not from cached per-document names.
- The existing desktop open/new/template and recovery paths replace `History` with `History::default()`; the tests model the same boundary without modifying these paths.
- No edit API, persistence schema, history stack, shortcut routing or graph code is changed.

## Verification

Run `cargo test --locked --bin NODES undo_redo_display`, `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features --locked -- -D warnings`, and `cargo test --all-targets --locked`. The repository's existing Check workflow runs on PRs and may use a synthetic merge SHA; check the exact commit represented by the run before claiming success.

Fixtures: empty Undo/Redo, checkpoint, Undo, Redo, new-edit branch invalidation, project switching, generic operation naming. Native Windows GUI hover, DPI, focus/keyboard and screen reader behavior still require manual verification.

Related draft PRs #951 and #1211 own history mechanics; #1586 owns operation boundary testing. This change deliberately stays display-only and must not be merged automatically.
