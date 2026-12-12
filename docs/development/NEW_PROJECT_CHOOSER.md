# 新規作品の開始方法 (stacked on #1128)

- Initial main audited: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.
- Prerequisite #1128: `50d699bd93458db5ba3a139f1dc3dcf7feff859d` (5 ahead / 3 behind initial main).
- This change adds a modal for File → 新規作品…, library, and both existing command routes. Tutorial practice stays on its original direct blank path. Normal startup and external/recovery launches remain unchanged.
- Empty: preserve current workspace. CAD: use #1128's Cad workspace. Node CAD: use #1128's Nodes workspace. All three call the existing empty Project constructor and existing replacement lifecycle. Workspace changes only after successful departure (including Save As).
- CAD shell is not independent geometry creation: #1134 / #1106 / #1133 and related work remain prerequisites. No fake CAD command, persistence schema, evaluator, renderer or new dependencies.
- Savepoint fixes #1590 and unsaved presentation #1666 are independent; this change keeps their ownership separate. #1692 covers normal launch and is not duplicated.

## Regression / Windows acceptance

Headless egui tests in `src/app/new_project.rs` exercise actual pointer events in File menu and modal; all three choices, Escape/Cancel, dirty Back, Discard and save old .morph before replacement. The tests are authored, not reported as passed without execution.

Run `cargo test --locked --bin NODES app::new_project::tests` (or the existing full Check job). On Windows, verify:
1. File → 新規作品… while editing a clean document; no replacement until a choice is activated. Cancel and Escape preserve document, selection, history and workspace.
2. Empty retains current mode. CAD shows the existing CAD workspace; node CAD shows the node editor. Each starts without demo nodes, path or old Undo history.
3. Dirty document: choose each explicit mode, then Back; mode and graph unchanged. Discard replaces the document. Save then proceed writes the old document, not the new one.
4. Untitled dirty document: Save then proceed opens Save As. Cancel does not change mode or graph; successful Save As writes the old document then enters the requested mode.
5. Check the chooser at Windows 100%, 150%, and narrow-window scaling; ensure all three choices and Cancel remain reachable. Verify recovery / native close / file drop priority.
6. Tutorial NewPractice still starts directly; launching a file or default app follows prerequisite behavior.

Windows native operation, Save As through the real picker and DPI screenshots are manual gates, not claimed as tested. Do not merge this Draft or its parent automatically.
