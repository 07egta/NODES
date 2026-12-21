# Long Japanese canvas notes (2026-12-08)

Pinned main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. Existing free-text Note and the existing
inline edit path remain in use. No saved fields or evaluator changes.

## Scope and coordination
- #1581 owns annotation-list access, editing from the list and paint order.
- #1176 owns headings, folding, descriptions, NUL sanitization and movement
  correction. This change does not implement any of those features. When
  integrating the shared canvas hunk, use the body rect after the title
  height and retain #1176's text sanitation/movement logic.
- #1157 owns nested group layout. Neither group code nor wiring is touched.
- Existing note editors grew vertically with text, beyond the canvas.
  The inline editor now uses a clipped scrolling viewport with wheel and
  scrollbar support; text selection is not treated as scroll dragging.
  Opening resets scroll state. Invisible editors surrender focus, as before.
- The old 4,096 UTF-8 byte limit, empty-string semantics and world positions
  are unchanged. Normal note editing/movement uses EditTracker's existing
  document-change vs calculation-change distinction.
- Existing app Undo/Redo queues evaluation unconditionally; changing the
  shared history/evaluation scheduling path is outside this increment.

## Authored regression tests
- `cargo test --locked --bin NODES japanese_note_can_be_created_edited_cleared_and_moved`
- `cargo test --locked --bin NODES long_note_editor_has_scrollable_content_inside_visible_canvas`
- `cargo test --locked --bin NODES canvas_note_edits_are_document_changes_but_do_not_schedule_evaluation`
- `cargo test --locked --test ux_tests edited_long_and_empty_japanese_notes_round_trip_without_graph_changes`
- Run the pre-existing offscreen/focus note fixtures too.
- The scheduling test checks the same EditTracker return value used by the
  production app to queue calculation, with a positive geometry-input control.
  It is not an instrumentation test of worker execution.
- Windows manual: at 100% and 125% display scaling, create a note, type with
  Japanese IME, paste 100 lines, scroll to the final line and edit it, clear
  it, click outside, drag it, save/reopen. Confirm unchanged nodes/wires
  and no new evaluation while editing. Check wheel and scrollbar behavior
  including text selection and resizing the window. Not yet performed.

Local git clone failed DNS; cargo/rustc/rustfmt unavailable. Authored tests
are not claimed passed. Exact head CI is recorded in Draft PR.
