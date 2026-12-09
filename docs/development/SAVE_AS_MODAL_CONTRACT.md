# Save As: desktop modal contract

Base: `ce63f51c848f4d91eea199396165a292f2e11f2d`. No persistence implementation, file format, atomicity, backup policy, dirty tracking, or title design changes.

The existing toolbar displays the editable `Project.name`, not the basename of `file_path`. Save As changes the active file path after a successful write, without renaming the project in memory. The fixture treats that distinction as the existing contract; a filename-based OS caption is not asserted.

## Run

```sh
cargo test --locked --bin NODES app::save_as_ui_tests
cargo fmt --all -- --check
```

The fixture drives Ctrl+Shift+S, real headless egui picker buttons, the app event dispatch, real disposable .morph files and ordinary Ctrl+S. It checks the active path, rendered toolbar title and dirty badge, loaded document contents, and untouched source/destination bytes at every relevant transition. It deliberately prevents real recovery writes. It is not a native Windows GUI or autosave test.

| Transition | Expected |
| --- | --- |
| Open source, edit | Title remains project title; dirty badge appears. |
| Select existing destination | Confirmation appears; neither file is written. |
| Return to filename entry | Active path and edited work remain; no writes. |
| Close overwrite confirmation | Picker closes; original path, dirty state, edited contents, both files unchanged. |
| Save under unused name | Active path switches; title unchanged, dirty clears; original bytes unchanged. |
| Approve overwrite of existing third file | Active path switches only upon success; title unchanged, dirty clears; both previous files preserved. |
| Ordinary Save after approval | Only newly active target receives later edit. |

Manual Windows follow-up: repeat the same sequence with three disposable project files at 100% scaling and compare source/destination hashes with `Get-FileHash` (before/after each action). Check title and unsaved marker after the dialog has closed and the next frame is drawn. Never use real work files for overwrite testing.

Related drafts: #1832 covers Save As vs Save Project Copy and subsequent save routing; #1590 covers savepoints/dirty/departure; #1915 covers picker-only naming and Escape; #1666 covers unsaved presentation; #1924/#1933 cover external-file conflicts. This fixture does not change or depend on their branches; reconcile shared app.rs module registration during integration.

Local Rust toolchain/checkout unavailable; authored fixture is not a passing result. CI status belongs in the PR description for the actual candidate SHA.
