# CAD workspace shell (#1061)

Base: `b6adb9e7688104acc1971ac87c617ca8b9fc0699`. No changes to renderer, scene model, file format, evaluator, or command algorithms.

- Fresh normal launch defaults to CAD and an empty graph; existing saved workspace keys, explicit file launches and screenshot launches retain their old behavior. The three quick switches are available without changing the document, selection, history, or primary camera. Node mode defaults to canvas/library without the preview; mixed mode defaults to both. Existing presets remain available.
- CAD hides the canvas and shelf and uses the existing preview, picking, cage and inspector paths. It displays all preview-enabled graph geometry without changing the saved node-mode filter. The right-side dock is resizable and can be hidden. The four-view layout uses three additional existing Viewport instances, separate camera caches, orthographic defaults and a shared adopted preview/selection. Small windows temporarily show one viewport and replace the side dock with a switchable central property/layer page. No new renderer.
- Existing app command search and file/save/export actions are exposed; hidden graph-edit shortcuts are not routed in CAD. Existing source-node inspector is explicitly labelled. No fake independent primitives, commands or layers. #1062 (independent scene), #1063 / #1106 (command runner, unmerged), #1064/#1065 (direct modeling), and #1016 (session layers, unmerged) must be integrated before the zero-node modeling acceptance test can pass. Current CAD shape creation/editing is disabled, and graph-backed imports are directed to Mixed. The layer dock is an explicit unavailable-state placeholder, not a second layer system.
- Related unmerged #1014 (DPI toolbar), #1021 (inspector), #1017 (camera) and #1016 share app.rs; keep their improvements and the primary preview extraction when integrating. Quad view currently uses separate render caches and supports selection; cage editing remains in the primary view. Arbitrary floating docking and performance measurements are not implemented; quad/dock choices are session-local.

## Verification

Headless egui tests cover actual mode screen headings and preserved document/selection/history, four-cell bounds and responsive collapse. Tests have not been compiled or executed in the authoring environment (cargo/rustfmt unavailable, Git DNS fails). CI and Windows desktop checks remain required. On Windows test fresh startup with no settings, all modes, saved existing presets, open/reopen existing .morph, resize at 100–200% DPI, select in each view, verify undo/redo history, camera state and pending-evaluation selection isolation, and verify hidden-canvas shortcuts cannot mutate graph. Verify true zero-node creation after #1062–#1065 integration. Do not close #1061 or #1050 based on this shell alone.

## Follow-up: CI formatting and state regressions

- The previous head `f4417e6098fc206998131db671086d856328cb22` failed [Check](https://github.com/07egta/NODES/actions/runs/47824158092) at formatting; compiler, Clippy, tests and Windows were skipped. Applied all 14 reported rustfmt hunks, not a local rustfmt run.
- Incorporated main `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd` without replacing its geometry work; the original and current main app.rs blob matched. Added a same-frame calculation-change guard before view selection and after primary cage editing; expanded headless coverage for hidden graph shortcuts, palette commands, actual undo/redo and short viewports. Related PRs #1014, #1021, #1016 still require coordinated integration. No changes to their separate feature implementations.
- This is still an unverified shell. New head CI and Windows desktop evidence are required. No local Rust toolchain or direct Git access; no passing check claimed.

## Follow-up: compact CAD dock and actual pointer routing

- At less than 620 logical points, the CAD viewport and property/layer dock are mutually accessible through two persistent tabs. The exact same dock content and panel toggles are used at wide and compact widths. Growing the window restores the side dock and four-view layout without changing the compact-page choice. The layer panel remains explicitly unavailable until its owner supplies the independent layer API.
- Added a headless egui regression that locates painted controls and sends pointer move/press/release events through `eframe::App::update`: CAD → Nodes → Mixed → CAD, narrow dock access, wide restoration, return to the viewport, and preservation of document, selection, Undo availability and quad preference. This is authored, not yet executed.
- No renderer, scene, geometry or individual CAD command changes. Keep the PR draft until exact-head CI, independent object/command integration and physical Windows evidence are available.

### Windows display evidence record (unexecuted)

Record the package source SHA (including the CI checkout SHA), executable SHA-256, Windows version, display resolution, OS scale (100/125/150/200%), app zoom, GPU and date. Use a disposable project/settings profile; do not delete the user's real settings. For each case record pass/fail/blocked, screenshot or video path, and observations:

| Case | Required observation | Status |
| --- | --- | --- |
| W01 | Clean normal startup: CAD selected, empty graph, no canvas/shelf | Not run |
| W02 | Existing project: click CAD/Nodes/Mixed/CAD; same file, selection and actual Undo/Redo | Not run |
| W03 | Single/quad and primary camera retention; select in each auxiliary view | Not run |
| W04 | Narrow window: both compact tabs usable; widen to restore side dock and quad; resize again | Not run |
| W05 | OS DPI and app scale independently varied; controls remain accessible | Not run |
| W06 | Existing project save/reopen, no mode-switch document mutation; pending compute cannot select stale geometry | Not run |
| W07 | True zero-node modeling and independent layer/property/command operations after #1062–#1065 integration | Blocked by dependencies |

Hosted headless tests and build artifacts are not physical Windows GUI evidence. Reuse #1174's native CAD acceptance capture for W07 rather than inventing an additional evidence pipeline.

## 2026-12-08 continuation: current main and session state

- Audited original head `dbf3cdfb2268b962fc714274c7b6a03130cc65d3`, current main `29305e2b9b9015ac1143966cab004438eed03623`: 4 ahead / 49 behind before integration. Applied all 12 main app.rs hunks after reconstructing the exact main file from the old base; carried main's entire tree forward, including partial 3DM export notices, picker invalidation and tests. No force push or change to main.
- Fixed the single rustfmt hunk reported by [Check 47842676294](https://github.com/07egta/NODES/actions/runs/47842676294). All later checks were skipped on that head. Re-run mandatory CI on the new head.
- Retain each visited workspace's panel choices in memory, including settings-write failures and screenshot/test contexts. Re-selecting the current mode no longer exits focus mode. Actual mode changes still exit temporary focus and cancel a pending canvas wire when entering CAD; committed edits, selection, camera projection, dirty state and Undo/Redo remain shared. Added a session-layout and redo-branch regression; previous pointer tests remain.
- No local cargo/rustfmt or git network access, no physical Windows desktop. New test not executed locally. #1134, #1169, #1133, #1137, #1016, #1014, #1017, #1021 and #1174 remain open/unmerged when inspected. Do not claim zero-node modeling or close #1050/#1061. Preserve pending independent object, command, layer and GUI changes when integrating.
