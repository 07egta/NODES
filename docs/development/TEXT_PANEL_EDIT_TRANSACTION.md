# TextPanel edit transaction

- Starting main audited: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.
- Dependency: Draft #686, exact parent `e5ec8f48659cafa1dca76df4eb600796af69a8d7` (5 ahead / 866 behind starting main). Main has numeric Panel but no TextPanel. This is a stacked UI-only change, not a duplicate text value implementation.
- #1008 (text operations adapter) changes text_nodes.rs, but not text_ui.rs; reconcile only the help sentence during integration. #1004 is independent text computation.
- Explicit apply (button/Ctrl+Enter); plain Enter is newline; cancel button/Escape restores committed string. No implicit application on focus loss. Draft is discarded on selection/context/revision or external text change.
- Existing egui multiline widget handles selection, native copy/paste and Unicode. The UTF-8 byte cap is the existing 20,000 byte limit; oversized edits remain invalid rather than truncating or changing the saved value.
- IME protection is local to TextPanel, not the shared input pipeline. Synthetic egui events exercise preedit and commit; actual Windows OS/IME integration remains a manual check.
- Only a UI call-site, editor, and user-facing help sentence change; no text operations, Value variants, dependencies, serialization or graph evaluation changes.
- Run: `cargo test --locked --bin NODES text_panel_edit_tests -- --nocapture`. Existing Check workflow runs all target tests on Linux and Windows. Confirm exact candidate SHA in push-triggered Check.
- Local Rust toolchain and GitHub network unavailable in execution container; compilation and tests not yet verified at authoring time.

## Windows manual acceptance (not yet run)

1. Open TextPanel; paste Japanese, empty lines, leading/trailing spaces and emoji; Enter creates another newline. Copy all with Ctrl+A/C; compare text in another editor.
2. Apply using both button and Ctrl+Enter. Inspect output and save/reopen using existing native project format. Check trailing newline and blank lines. 
3. Make changes; click elsewhere; committed value is unchanged. Cancel button and Esc restore previous text, including empty string.
4. Using Microsoft IME, type kana, select candidate, press Enter; no extra newline and no graph commit until Apply. Cancel a conversion and click elsewhere during conversion; no uncommitted prediction should be published.
5. Paste above the existing byte cap; verify Apply is disabled and original value stays intact. Trim under the cap and retry.
6. Switch selected nodes, undo/redo an applied value, or replace a project; no old draft should be applied to the new context.
