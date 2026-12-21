# Canvas annotation list and paint order — 2026-12-08

Base main: `29305e2b9b9015ac1143966cab004438eed03623`. Scope: desktop canvas display only.
Related existing Drafts: #1176 owns group descriptions, folding, note headings,
duplicate-member drag and common movement delta; #1157 owns nested group bounds
and ordering. This change deliberately does not add those fields or repeat those
changes. The existing note body can hold descriptions. Main is not merged.

## User behavior
Right-click empty canvas, open グループ一覧・編集 or メモ一覧・編集. Expand
an item, select its live members, edit its name/color or edit a note's multiline
body even if covered or offscreen. Order is vector order, last painted first
in the list (topmost within that annotation type); 最前面/最背面 rotates the
existing vector without changing the order of other entries. Groups remain behind
nodes; notes retain their existing layer relative to other canvas objects. No
new fields, graph/evaluator, Cluster, CAD layer or history implementation.

## Reproducible fixtures
- `cargo test --locked --bin NODES annotation_order::tests`
- Order: [0,1,2,3] -> front(1) [0,2,3,1] -> back(2) [3,0,2,1].
  Already at edge, empty and invalid index are no-ops.
- Two overlapping groups share A; target [A,B], cover [A,C]. A=(100,100),
  B=(340,120), C=(340,260). Move target to front, drag the coincident
  band +18,+6 screen px. At zoom .75/1/1.25 expected world shift
  (24,8)/(18,6)/(14.4,4.8) for A and B, C unchanged.
- Equal names, stale/duplicate membership selection, three coincident notes,
  exact annotation order/coordinates and graph nodes/wires on JSON round-trip;
  UTF-8/NUL and existing caps. Existing group drag tests also cover small
  pointer jitter and threshold behavior.
- Headless egui fixtures do not establish real Windows UI or popup rendering.

## Manual acceptance (not yet run)
1. Create three Number nodes and two partially overlapping groups as above,
   with different colors and identical names. Open the list from empty space,
   verify reverse paint order and select the covered group. Only its live
   members are selected. Change its Japanese name and color.
2. Bring the covered group to front; check the coincident label is now clickable.
   Drag it at each zoom; compare expected delta above. Other members of the
   rear group are stationary. Send it to back and check the previous winner.
3. Create two notes at the same position (drag one on top of the other).
   Edit the covered note from the list, including a newline and Japanese text;
   move it to front and check the right note is visible/editable. In-place
   note edit must not survive a reorder under a different vector index.
4. Save/reopen, verify names/colors/text/order, nodes/wires unchanged except
   the intended position changes. Inspect existing Undo/Redo manually.
5. For #1157 integration, preserve its outer-before-inner invariant; the
   explicit order controls apply to peers once integrated. #1176's new
   description/heading fields require a separate integration decision.

## Evidence
Local checkout unavailable (GitHub DNS failed, cargo/rustc/rustfmt absent).
Existing Check workflow covers fmt, all-target check, strict Clippy and tests.
Exact head status is recorded in the Draft PR. No claim of CI success, actual
Windows behavior or runtime performance until verified.
