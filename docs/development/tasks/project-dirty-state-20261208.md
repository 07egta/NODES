# Project dirty/savepoint audit — 2026-12-08

Baseline main audited: `29305e2b9b9015ac1143966cab004438eed03623`.
Main advanced to `54b8034b38e25038460ccc14e0ae30952ddf6565` during work;
the app.rs blob was identical, and the two new commits touch only math nodes
and project diff tests/code. Included that main tree in a non-force merge.
Scope: desktop dirty status and departure
decisions, not persistence codec, history storage, recovery implementation,
save fault injection, IPC or CAD geometry.

## Findings on baseline
- `queue_compute` increments an **evaluation** revision. A name, controls or
  layout-only node edit does not necessarily increment it. It cannot identify
  the last persisted document. History can return to a previous document while
  the evaluation revision continues to advance.
- Undo/redo unconditionally set dirty; restoring the actual saved content
  remains marked unsaved. `dirty |= edited` also makes a successful save before
  end-of-frame tracking dirty again. Departure requests before the tracker
  finishes can see stale dirty=false and replace the edited document.
- Save/Save As update the path only after success; failure must not advance
  the clean baseline or execute a pending exit. The normal save/backup
  implementation and picker cancellation are retained.
- A recovered project has no clean baseline until a successful explicit save.
  New/template/loaded documents retain the original initial-clean policy.
  Pan/zoom alone remain non-dirty per existing `document_changed`; signed
  zero is compared via the existing parameter-bit check.

## Narrow fix and fixtures
Keep one last-clean Project snapshot, replacing it only after successful save
or intentional document replacement. Use the existing document comparison
rather than evaluation revision equality; no extra comparison on idle frames.
Refresh at edit/Undo/Redo and save/departure boundaries. This adds one retained
Project clone, plus comparisons on edited frames and explicit boundaries;
memory and latency are not measured. The recovery selection path only marks
the savepoint absent to preserve its existing dirty policy; recovery storage,
rotation, cleanup and scheduling are unchanged. In particular, a recovery
snapshot already produced before Undo to clean may remain until explicit save;
that lifecycle needs separate review, not an untested cleanup here.

The independent app fixture uses actual NodesApp, EditTracker, History,
persistence results and native egui close events; private temp files are
created using ordinary APIs (missing parent / directory destination for
errors). It covers:
- edit, Undo/Redo to either side of a savepoint, rename without new evaluation;
- save before end-of-frame tracking, signed zero, non-dirty pan/zoom;
- Save As Escape cancellation/failure/success, source bytes and destination identity;
- departure in the same frame before tracking;
- dirty/clean native close and failed/successful Save then Exit;
- untitled Save then Exit: deferred path cancellation/success/failure;
- existing SubD cage edit script payload, Undo/Redo and reload.

Picker choice and confirmation's Save callback are exercised at their actual
application methods, not via synthetic mouse clicks. Escape in the save picker
is exercised through the actual modal; the existing app test covers Escape
from confirmation. Manual Windows acceptance remains necessary:
1. Open a saved work, change a node value/name/position and edit a SubD cage.
   Observe the unsaved label and close confirmation; use Back/Escape.
2. Save; edit; Undo to savepoint; close (no prompt); Redo (prompt).
3. Use Save As, cancel it, verify old path, dirty and unchanged old bytes.
   Retry using a new destination, verify new path/clean and reopen both works.
4. With a dirty work, choose Save and continue on Exit; if destination is
   unavailable, ensure window remains open, dirty persists, and retry works.
5. Untitled dirty work: Exit -> Save -> cancel destination; ensure it stays
   open, and a successful subsequent Save -> Exit closes it.

Main does not yet contain independently persisted CAD scene objects (#1134);
the existing cage-backed CAD payload is tested, not the separate object
feature or physical viewport gesture. Do not claim independent CAD object
coverage until that PR is integrated. #1448 (codec), #1468 (stale-save/IPC),
#1134 (CAD scene), #1088 (control editing), #1510 (fold persistence) are
adjacent; #1468 touches save_to and #1134/#1510 extend document_changed.
Preserve their respective semantics when integrating. No changes to those
branches, codecs or History/EditTracker internals.

## Verification
Rust/Cargo/rustfmt not installed in the current container; direct git clone
DNS is unavailable. Tests are authored, not locally executed. Existing Check
workflow covers Linux fmt/check/strict clippy/tests and Windows tests.
Run on the exact PR head/tree:
```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --bin NODES project_dirty_state_tests
cargo test --all-targets --locked
```
Windows native dialog, CAD pointer interaction and recovery lifecycle are
unverified. Keep Draft; do not merge or claim CI passed without run evidence.
AI-generated: ChatGPT.
