# Command palette keyboard fixture

Scope: `src/command_palette.rs` only. Do not change search scoring,
registered commands, node-palette categories, keyboard bindings, or app
command dispatch. The dedicated CI job checks out the PR **head** commit,
not the temporary GitHub merge commit, and asserts the exact target SHA.

| Fixture | Input and expectation |
| --- | --- |
| Navigation | Up/Down wrap in either direction, even after a shorter filtered list |
| Enter | Execute the selected enabled command once and close the palette |
| Escape | Close without dispatch; release query-field focus for normal shortcuts |
| Return focus | Restore the widget previously owning focus when available |
| No results | Arrow keys keep cursor at zero; Enter does not execute or close |
| Disabled command | Enter does not execute and leaves palette open |
| Query mutation | Rebuild the visible result list after TextEdit changes; suppress Enter and clicks that frame |
| IME | Ignore navigation/Enter/Escape during an active preedit or commit frame |
| Reopen | Reset search, selection, and pending focus request |

Run: `cargo test --locked --bin NODES command_palette::tests::`.
CI also performs `cargo fmt --all -- --check`. Exact-head pipeline:
`.github/workflows/command-palette-keyboard.yml`.

Manual Windows verification still required: focus restoration from a real
focusable widget, keyboard repeat, Japanese IME, high DPI, and entry/exit
while other app dialogs are open. This fixture does not verify the search
ranking algorithm or the command catalog.
