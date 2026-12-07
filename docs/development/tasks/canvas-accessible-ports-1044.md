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
