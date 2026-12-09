# CAD object Copy/Paste session contract (Draft)

## Baseline and dependency

Main at task start: `81d759c0149ca1969e0fa13d98c2c6f274322ab2`. This branch is **stacked on Draft #1858** (`5d4446faa72c1e5d818485427b9f30d1772ae66f`), which itself depends on #1222 and #1134. Main does **not** yet own a selectable independent CAD scene or native viewport Ctrl+C/Ctrl+V command. Existing `app.rs` clipboard commands currently manipulate **nodes**, not independent CAD objects. No app.rs, graph/node clipboard, Panel text editor, persistent-ID layer, or serialized project schema is changed here.

## Operations

- `CadClipboard::capture(project, selection, cancel)` snapshots distinct, existing selected CAD object IDs in caller order, including their exact existing local `Value` geometry, metadata (Japanese names, layer, RGBA, attributes) and transform. Missing or duplicate IDs and cancellation return an error without publishing a new clipboard snapshot; application code should replace its previous clipboard only on success.
- `CadClipboard::paste(project, cancel)` stages every insert and transform in a **temporary candidate** project using the existing `cad_insert`/ `cad_set_transform` codec and validation. Publish only when all inserts succeed. Empty clipboard is a no-op, no new ID or project edit.
- `paste_and_select(clipboard, project, selected, cancel)` returns a bool indicating a nonempty successful paste. Only then is selected replaced by exactly the newly pasted IDs. Failed or empty paste preserves previous selection. The frontend must register **one** existing History checkpoint before a successful paste; no new history or ID implementation is added.
- Snapshots are detached from live source edits and source links; post-paste objects can be edited independently. A new cross-process, OS, or interchange clipboard format is **not** created; the clipboard is intentionally in-memory. Existing node and Panel clipboard paths remain unmodified.

## Acceptance fixtures

`cargo test --locked --test cad_clipboard_operations`

- Capture two different shapes in a non-default selection order, then paste: compare geometry, transform, Unicode name, layer, RGBA, custom attribute, source immutability, new object IDs and selection. Round trip the complete document; check single History undo/redo checkpoint.
- Edit sources after Copy, then Paste: the captured geometry/attributes stay unchanged; editing the resulting CAD objects does not affect sources.
- Empty clipboard, duplicate/stale source ID and cancelled Copy: document and prior selection remain unchanged.
- Cancel Paste during its operation: no partial insert or selection mutation; a subsequent valid paste still works.

## Integration limitations

This is a **document/session operation fixture**, not a finished native Ctrl+C/Ctrl+V UI integration. The CAD selection owner, viewport event routing, focus guard for text edits, Windows clipboard event host and explicit mode switch must first be merged from their separate Draft branches. Do not hijack the graph clipboard or Panel editor and do not treat node IDs as CAD IDs. This branch should be reviewed and integrated *after* #1134 → #1222 → #1858. On the exact PR head, inspect Linux/Windows GitHub Actions results, run `cargo fmt --all -- --check`, `cargo check --all-targets --locked`, `cargo clippy --all-targets --locked -- -D warnings`, and `cargo test --all-targets --locked`; native GUI focus/shortcut acceptance remains separate.
