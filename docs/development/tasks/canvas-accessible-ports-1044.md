# Normal canvas accessibility / multi-port migration (2026-12-07)

Refs #1044, #406, #628, #631, #636. Base: `b6adb9e7688104acc1971ac87c617ca8b9fc0699`.

## Boundaries
- #1042 native graph, #1043 evaluator, #1045 project codec are separate owners. Main still stores one source NodeId per input and one output per node. Do not introduce a parallel endpoint graph or encode fake named outputs as independent wires.
- #312 and #867 already provide staged adapters; #746 is an experimental separate editor; #873/#876 are merged inspector improvements, not native canvas.
- Open #1007 owns Shift continuous connection and hover; #803 wire culling; #884 wire-drop palette; #997 captured gestures; #891 layout; #1013 global keyboard bindings. Actual canvas/app patch hunks were inspected. Keep keyboard dispatch narrowly isolated and coordinate #1013's dispatch integration.
- #628 and #631 can progress against existing primary-output Graph::connect/disconnect and app EditTracker; later replace only endpoint lookup/dispatch with native graph APIs.
- Persisted collapse requires explicit display metadata and compatible history/codec changes coordinated with #1045. Nested groups require the existing group schema contract. Principal is a data-matching semantic, not a display flag; do not fake it. Ctrl rewiring/fan-in ordering need the stable model contract and integration with #1007.

## Acceptance gates
Normal desktop XYZ/Dispatch independent outputs, ordered fan-in, modifier gestures, groups, Principal, collapse and saved restoration remain outstanding. Windows GUI at 100/150/200% DPI, Undo/Redo, reload, type/cycle/baked rejection and actual keyboard navigation must be checked on the final integrated SHA. Local Rust toolchain and direct Git DNS are unavailable in this chat runtime; no green checks claimed.

## Implementation checkpoint
- Added explicit F6 keyboard socket mode with deterministic Tab/Shift+Tab traversal, Enter connection, Delete/Backspace input cut, Esc cancellation; delegates to Graph and does not hold a parallel model. F6 avoids changing existing plain Tab node search outside the mode. Existing EditTracker remains the sole edit-history integration.
- Added three shape-distinct, theme-token status flags. Disable and fixed use existing CanvasOutcome actions; preview uses existing per-node toggle. Updated Japanese user guide and shortcut list. Shared guide/shortcut hunks of #1007 checked (different insertion points); #1013 keyboard dispatcher still requires manual integration.
- Added source-level tests for key routing, deterministic ordering, connect/cut, cycle atomicity, cancellation, logical-point reveal, nonoverlapping flag hit targets, and an egui RawInput keyboard sequence. No local compile or test run. Native screen reader, actual Windows DPI and clicking flags through the full app remain unverified.

## Follow-up
- Preserve Delete-selection safety when a pointer/IME event interrupts active keyboard wiring. Bounded traversal tests now assert the actual connected edge before cutting. Added real egui pointer flag test and existing EditTracker history round-trip test. Source only; these tests have not run.
- New F6 shortcut is a local design choice to preserve ordinary Tab node creation. It must remain reserved when #1013 is integrated; its local mode dispatch must run before the global dispatcher and release focus on modal/IME/pointer transitions. Screen reader/real DPI tests and the integrated port-model migration still outstanding.

## Follow-up 2026-12-07

- Inspected latest main db4e2d07ffa13e790e50d19e52a29ba082d2fdcd. Existing PR #1115 was 23 commits behind; all six changed files were unchanged between its original base and inspected main. Preserve the existing branch and merge ancestry without touching main.
- Previous Check 47824309991 failed at rustfmt (job 146646537068); six exact formatting hunks applied. Subsequent checks were skipped, not passed.
- Session-only compact display via header context menu. Shared display geometry for card, wires, target hit, keyboard focus, group bounds, fit and minimap; do not alter graph/codec/autoplacement. Compact parameter inputs are hidden, not removed. Clear transient state on history/project restore; persistence explicitly deferred to the display metadata contract (#1045). Two additional regression tests: scaled-DPI compact keyboard wiring and existing tagged XYZ/Dispatch independent routing with stale compare-and-replace rejection. These are not native multi-port normal GUI tests.
- #1157 owns nested groups/Ctrl input rewire, #1007 Shift continuation. Reconcile actual hunks on shared canvas. Native ordered fan-in, Principal semantics, persistence, Windows GUI, and exact-head CI remain pending. Do not close issues or merge before acceptance.

## Follow-up: keyboard focus and downstream acceptance

- Continue #1115 only, against the same main and existing head 07676de3e38507eff475b369a883bd3d63e74b9d. The keyboard mode now releases before handling keys when another widget owns focus. Delete/Enter/Tab remain available to that widget; no graph edit should occur on this transition. The normal canvas accessible label/status bar also identifies the current incoming connection and its ordinal, including stale selection feedback. No-op reordering checks the expected sequence rather than reporting success for a stale snapshot.
- Extend the existing ordered-input fixture to cover stale no-op and selection labels. Extend the tagged keyboard XYZ/Dispatch fixture with explicit 3/7/11 coordinates, input list 10/20/30/40 and repeating 1/0 pattern. After roundtrip, assert all five downstream numeric trees (3, 7, 11, [10,30], [20,40]) using the existing PortEvaluator. The new regression is source-level, not an executed Windows result.
- Add an egui focus-transfer test for Delete/Enter/Tab, with graph equality and event preservation. No change to graph/evaluator/codec/search/auto-layout, and no new production backend. Native fan-in/socket rendering, Principal, durable collapse, cross-PR merge and Windows acceptance still pending. Local Rust tools and direct GitHub DNS unavailable; CI must verify the new head. Do not close issues.

### Named output declaration and stale-selection follow-up

The ordinary card now shares the primary Result name/type caption, logical
pointer hit rectangle and explicit connected/unconnected tooltip with the
endpoint presentation layer. Its Graph is still primary-only; no secondary
socket is advertised as routable in the ordinary editor. The UI boundary now
reads ordered OutputPort descriptors rather than a list of anonymous sockets.
Anchor lookup and accessible labels use stable PortRef identity; a removed
output cannot be selected or connected through the old ordinal. The tagged
XYZ/Dispatch test exercises row hit rectangles, downstream values and an exact
A-only cut. A separate test-only sparse declaration fixture exercises reordered
and removed dynamic IDs, labels/types, nonoverlapping expanded/compact output
rows at several canvas zooms, and stale-source rejection. The dynamic rows
extend below the primary footer: actual native card height, pointer routing,
wire anchors and per-output evaluation still need the #1117/#1130/#1118
integration; the fixture does not establish Windows DPI or production support.
The previous head passed formatting and cargo check but failed strict Clippy
on two untyped float stroke widths; both were explicitly typed as f32. No
local Rust toolchain or direct Git network is available. All checks on the new
head remain subject to exact-SHA CI.
