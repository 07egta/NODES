# Windows Japanese IME audit / 実機確認手順

Base: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`. Native eframe/egui 0.33.3; no new dependencies.

## Findings and bounded repair

The upstream [TextEdit implementation](https://github.com/emilk/egui/blob/0.33.3/crates/egui/src/widgets/text_edit/builder.rs) inserts preedit into its mutable text buffer and reports changes. The [egui-winit bridge](https://github.com/emilk/egui/blob/0.33.3/crates/egui-winit/src/lib.rs) delivers native preedit, commit and disabled events. The old inspector name and text parameters published that buffer directly; graph find also moved selection on preedit. The old search guards inspected the mutable events queue, which can already have been consumed, and accepted repeat Enter on the following frame.

Use a per-widget temporary draft while composing; publish only completed/ordinary edits; discard uncommitted text on cancellation, external value change or focus interruption. Keep the egui native IME output/anchor and OS candidate window. Search lists keep the last committed query until completion. Terminal frames and repeat Enter/Escape cannot activate search actions. Ordinary Escape and Enter outside composition retain their existing roles. Preserve existing byte/character limits and remote-name validation. No changes to ranking, bindings infrastructure, DPI, persistence or evaluation.

Target: library search, Tab/Ctrl+K node palette (including wire-drop), Ctrl+F graph find, inspector node name, PathMapper and SplitTree text parameters, RemoteSend/RemoteReceive channel names. The project toolbar name is not modified because #1014 owns the toolbar; the separate Ctrl+Shift+P command palette is owned by #807; #1013 owns bindings, #1021 numeric inspector, #700 shared palette command rows. Other editors (notes, group/cluster names, script/formula/G-code, dialogs) need separate integration/verification. Windows native candidate layout cannot be verified by headless egui. Multiple separate IME transactions within one frame and unusual backend event sequences remain to be checked on hardware; this change prioritizes keeping uncommitted text out of the graph over preserving an ambiguous edit.

## Automated checks (authored, not yet executed)

`cargo test --bin NODES app::ime_input::tests` exercises raw-vs-consumed events, coalesced terminal Enter, held Enter, idle frames, cancel and real headless TextEdit value/focus/IME output. Run existing inspector name tests and whole Check workflow (fmt, clippy, test on Linux/Windows). Native IME output merely proves the widget emits an anchor, not candidate visibility or OS behavior.

## Windows 11 real machine

1. Record Windows build, Microsoft Japanese IME version/settings, NODES exact commit, GPU, display scale and keyboard. Start with a disposable project and two differently named nodes. Enable Microsoft Japanese IME with Japanese input mode (hiragana).
2. In library and Tab/Ctrl+K node search type `まる`, Space to show candidates, use arrows and Space, and Enter to confirm `丸` (or `円`). Verify preedit appears only in the editor, list keeps the previous committed query, candidate window appears near caret, selection does not move and no node is added. Separate fresh Enter selects the current result. Repeat with wire-drop search.
3. Repeat Ctrl+F with a name matching two nodes. During preedit, Enter and arrow keys must not move selection/camera. Commit updates the query; a later fresh Enter/Shift+Enter navigates normally. Cancel with Escape; search stays open; a later separate Escape closes it.
4. In inspector node name select a substring of `元の名前`, enter `にほんご`, cycle candidates, hold Enter briefly, confirm `日本語`. During preedit, compare name in canvas, Ctrl+S saved copy, and undo/history; none may contain preedit. After commit verify exactly one replacement, no accidental duplicate or close. Test Escape cancellation with selection, insertion in middle, 512-byte boundary and rejected overlong Japanese paste. Confirm ordinary ASCII edit still works.
5. RemoteSend/RemoteReceive: existing channel remains unchanged during preedit; commit a valid Japanese channel once; cancellation must retain original; duplicate-name validation still applies. For PathMapper/SplitTree use invalid Japanese preedit over an existing valid pattern: no transient evaluation error or persisted mutation; cancel returns original. Test ordinary ASCII syntax afterward.
6. Repeat with idle frames, Enter/Escape during conversion, holding Enter after commit, empty preedit, changing focus by click/Tab, Alt+Tab away/back, clicking search clear and reopening. Capture video showing caret and candidate list, before/after save and reload, and undo. Verify no stuck candidate/ghost text. Test with standard Microsoft IME and optional previous-version compatibility setting. Record any coalesced multiple-commit anomaly.
7. Mark each case PASS/FAIL/NOT RUN with build SHA, reproduction, screenshot/video and saved fixture. Do not mark native verification complete based on CI alone.

Current environment: GitHub connector only; no local Rust toolchain, direct Git clone DNS failed, no Windows interactive GUI. No Windows real-machine evidence or CI success claimed at authoring.
