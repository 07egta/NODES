# Normal-canvas endpoint menu — #1044 / #1395 / #1399 (partial)

Audited main: `29305e2b9b9015ac1143966cab004438eed03623`.
This stacked draft starts from #1115 head `f48a7bb67b12ed843331c8333778fb2a38c777fa` rather than modifying that branch.
No changes to evaluation, persistent IDs, graph data model, codec or experimental editor.

## Scope
- Ordinary GraphCanvas input socket context menu lists the connected source identity and type.
- Each row offers exact-source cut; previous/next moves appear only for a backend that reports multiple incoming endpoints. Deferred commands compare the full observed sequence, not the displayed row number. The keyboard and pointer share the exact-cut primitive.
- Ordinary wire midpoint cut also carries the observed source. Context menu widget identity includes the existing graph epoch.
- Parent Check 47938555262 failed formatting; applied the five reported rustfmt hunks to this branch only.

## Tests authored (not executed locally)
- `pointer_input_edit_reorders_and_cuts_exact_endpoint`: ordered UI contract fixture, including two IDs of the same source node, stale order, boundary rejection and single-cut.
- `pointer_cut_preserves_replacement_and_other_input`: real legacy Graph, stale source rejected and other input preserved.
- `normal_canvas_input_menu_cuts_only_the_clicked_input`: raw egui pointer events on ordinary GraphCanvas; other connection remains; no unsupported move buttons for single-source Graph.

## Audit and remaining gates
- #1117 `09673247367e890f9c847fe44fa79cb33782da09`: native ordered model draft, Check 47938361373 failed; ordinary Graph still stores one NodeId per input.
- #1130 `09ab7845f2e906ab4c988c7095732936ad80432b`: evaluator draft, Check 47938348284 failed; production app still uses ordinary Graph.
- #1115 `f48a7bb67b12ed843331c8333778fb2a38c777fa`: keyboard and endpoint abstraction, Check 47938555262 failed fmt; Windows skipped.
- #1118 `59c122ca2f9e369cba930c8f72325eecccfe0a84`: separate tagged persistence bridge, Check 47934638141 success; not ordinary save integration.
- #1159 `14050d84074a0b45948b111e0e7c4929f668ca45`: cross-boundary E2E draft, Check 47841787106 success; not physical GUI verification.
- #1219 `8bfa078ab14e97dbc19f5db40dff198a2c3d3e0c`: clipboard draft, Check 47937835666 failed.
- #746 remains an opt-in editor; its named ports do not establish default canvas support.

The normal app still uses the legacy Graph, not PortGraph. The ordered fixture exercises the UI command boundary only. This draft does NOT deliver native XYZ/Dispatch sockets, true fan-in, production reorder, or save/reload and evaluation of native endpoints. Do not close any issue or merge until #1117/#1130/#1118 are integrated and normal canvas geometry, hit testing, drag, wire rendering, history and persistence all consume the same native endpoint sequence. Do not use legacy materialization or the experimental window as acceptance.

## Verification commands / physical Windows gate
Run exact-head Check (Linux/Windows), including fmt, check, strict Clippy, all-target tests. Local Rust and direct Git DNS unavailable.
Manual on Windows after native adoption: normal launch without flags; XYZ separate X/Y/Z and Dispatch A/B consumers; drag distinct outputs; connect A/B/C to one ordered input, move B up and C down, cut only one, reject invalid/stale edit; undo/redo, save/reopen/copy; 100/150/200% DPI and zoom. Verify numeric order via independent noncommutative oracle. No physical testing claimed.
