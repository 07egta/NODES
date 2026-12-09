# Independent CAD selection operation boundary

Draft only. Do not merge to main or parent. Starting main `81d759c0149ca1969e0fa13d98c2c6f274322ab2`. Stacked on #1865 `324d71c04647faf4b68565330b8af3bd2366c0e0` (advanced from `e6db67328cc12b00a450590e0912e3dae1a8f4e0` during work; its real geometry fixtures and formatting changes were retained), which already owns native ObjectId eligibility (including layer/object visibility and locks). #1128 is the workspace shell, #1134/#1471 own the scene/layers. #1018 owns graph-preview NodeId picking. #1680 owns list filtering/single selection and #1801/#1803 own performance audits. None of these provides the integrated independent viewport picker on starting main.

## Contract

- Main shortcut help (`src/ui_polish.rs`) advertises Ctrl+A and Shift-click add/remove. This API provides SelectAll and Toggle for those actions when the independent CAD viewport owns input. Plain click replaces selection, a confirmed empty click clears, modified empty click leaves the selection intact.
- Add and Remove are explicit idempotent operations for hosts that use the existing preview proposal's separate Shift-add/Ctrl-remove convention (#1018); the actual modifier dispatch is intentionally not changed here. No new combined-modifier binding is established.
- Invalid, hidden, locked, filtered or stale hit IDs cannot clear unrelated live selection. Revalidate membership through the existing eligibility API. The caller must distinguish a confirmed miss from no gesture, a canceled gesture, or an unavailable/stale projection. Never cast NodeId to ObjectId.
- Ctrl+A must apply only to selectable native objects, not graph nodes. The host must gate it on focus/text input/modals and prevent cross-workspace routing. Clear is explicit; do not steal Escape from modals/commands. Clear transient selection on document replacement even when numeric IDs coincide. Selection does not change project, persistence, undo or geometry.
- No rectangular selection, node canvas, hit-test math, renderer, command runner or workflow modifications.

## Evidence

Five integration test functions in `tests/cad_selection_operations.rs` exercise real CadScene insert/delete and the existing filter, not a synthetic selection implementation. Run `cargo test --locked --test cad_selection_operations`, then `cargo test --locked --test cad_selection_filter` and `cargo fmt --all -- --check`. Local Rust toolchain unavailable; tests authored but not executed locally. Parent #1865's Check 48062571070 failed formatting, Windows skipped. Inherited formatting issues outside this scope are intentionally not changed. Verify candidate exact SHA separately.

## Required host/Windows follow-up (blocked)

After #1128/#1134/#1471 and the native picker are integrated, test genuine single click, Shift-click add/remove, repeated click, blank click, modified blank click, Ctrl+A with zero/multiple eligible objects, explicit deselect, text-field/IME/modal focus, stale pick and document replacement. Check that node-canvas selections and rectangular selection are unaffected, and that selection alone does not set dirty or create an undo entry. These GUI cases are not executed by the library fixtures and are not claimed complete.
