# Normal CAD Polyline operation acceptance fixture (#1064)

Status: **BLOCKED on normal-CAD command availability; manual fixture, not a passed test.**
Audited main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.
This is a host-operation fixture only. It does not add a Polyline command, simulate it with nodes, change a kernel, or depend on an unmerged branch to build.

## Scope and coordination

At the audited main tree, `src/command_palette.rs` registers application actions, not a normal-CAD Polyline command. `src/sketch_ui.rs` has `Tool::Polyline`, but it edits a graph-owned constrained sketch script; `src/app.rs` invokes that inspector with a graph and node ID. It is not the node-free normal-CAD workspace in #1061/#1064. Do not use either a sketch or a Grasshopper Polyline/Join node as evidence for this fixture.

Related changes inspected (not assumed merged):

- #1106: `src/cad_command.rs` provides typed sessions for Line, Box and MoveBrep, and generic cancellation; not a Polyline point-entry session.
- #1133 (head `5b4299eb22932dde0de4a59d30713fb66f1e5d05`): native `CreateRequest::Polyline` accepts a complete vertex list and closure flag, with geometry and cancellation regressions in `tests/direct_creation.rs`. It accepts one repeated explicit closing vertex, rejects zero-length consecutive edges and too few vertices, and refuses a closure mismatch. Do not duplicate that adapter or test its internals here.
- #1485 (head `02e24271f0f6fc7e3920fcff39836aa956ac1acb`): `PrimitiveInput::Polyline`, work-plane numeric resolution, scene insertion and round-trip fixtures; its integration document explicitly leaves normal GUI command/mouse capture and gesture routing open. Do not duplicate those API-level tests.
- #1124/#1463: command host/CLI parity; #1134: independent CAD scene. No modifications to these files or branches.

This fixture isolates the missing interactive point-entry lifecycle: the real command host, staging multiple points, finish/close, duplicate feedback, cancellation, and one native object commit. The names Start, Point, Finish, Close and Cancel below are semantic actions, not claims about implemented command tokens or shortcuts. Map them to the actual shipped controls before executing; if a required route is absent, mark that case BLOCKED, not PASS.

## Reproduction environment

1. Use a Windows 11 desktop build with an identified source SHA and version; record display scale, GPU and driver. Use an isolated disposable project and do not open a user work file. Start the actual normal CAD workspace with the node canvas hidden, not a sketch inspector.
2. Select the world XY plane and mm units. Disable optional snapping/automatic point adjustment through existing controls where possible; do not change global snap behavior. Use exact numeric world coordinates for the analytic cases. If numeric world input, command routing, or native scene inspection is absent, mark the affected case BLOCKED. For pointer repetition, record the resolved world coordinates and use existing snapping only as needed.
3. Record a baseline B for each case: native object IDs/count, selection, existing graph nodes/wires, document dirty state, and available Undo/Redo entries. Where possible use a previously saved project with an unrelated sentinel native object far from the test coordinates. Preserve its geometry, attributes and ID. Reset to B before each case; do not reuse another case's uncommitted state.
4. After starting Polyline, record whether the command shows the pending point count and preview. After each accepted point, ensure no persistent object or hidden graph node has been inserted yet. Observe history/document dirty state separately from transient preview and command UI.
5. Use the real normal-CAD input path to finish/cancel. Inspect the native curve via existing object/measurement APIs or inspector; do not infer geometric closure or length from screen pixels. Record method and tolerance. Without a native measurement/inspection path, mark the geometry assertion UNVERIFIED.

## Fixed coordinate data

All positions are world coordinates, mm. Keep accepted order and do not reorder vertices.

| Symbol | Coordinate |
| --- | --- |
| A | (0, 0, 0) |
| B1 | (3, 0, 0) |
| C | (3, 4, 0) |
| D | (3, 4, 12) |
| E | (6, 4, 0) |

Analytic lengths: AB1 = 3, B1C = 4, CD = 12, CA = 5, CE = 3. The open A-B1-C-D path has length 19 and the closed A-B1-C-A path has perimeter 12. These are independent analytic values, not sampled-renderer measurements. Proposed measurement tolerance: 1e-6 mm absolute for these small exact fixtures (record the observed value; a rounded display alone is insufficient). These tolerances are fixture oracles, not changes to shared geometry tolerance.

## Operation cases

| ID | Actions (in order) | Required observation |
| --- | --- | --- |
| PL-01 | Start; A; B1; C; D; Finish | No commit after individual points; preview follows ordered segments. One native open curve with ordered vertices A,B1,C,D, endpoints A,D, length 19; no graph edits. Finish clears pending state. |
| PL-02 | Start; A; B1; Finish | Minimum open path: one native open curve, endpoints A,B1, length 3; no early commit. |
| PL-03 | Start; A; B1; C; Close (and Finish if the documented UI requires it) | Exactly one closed native curve, three nonzero segments AB1, B1C, CA, perimeter 12. Closing is not another committed object. |
| PL-04 | Start; A; B1; C; A; explicitly Close/Finish according to host | Test the explicit return-to-start path. If supported, same closed geometry as PL-03 with one seam only. If the UI treats a repeated start as an open endpoint instead, it must clearly reject invalid closure or require the documented Close action; no zero-length seam, unintended open/closed reinterpretation or extra object. An unavailable explicit route is BLOCKED. |
| PL-05 | Start; A; B1; B1 (same resolved point); C; Finish | Duplicate consecutive vertex is rejected with visible feedback or refused at finish; no zero-length edge or silent invalid commit. If the UI explicitly rejects the duplicate early and continues, the committed open A-B1-C path has length 7. If finish refuses, baseline persists; recover through the documented correction/cancel path. Record which behavior occurred. |
| PL-06 | Start; A; Finish; Cancel if still active | An insufficient open path cannot commit; no native object/graph edit/history entry. Command must remain safely correctable or terminate with explicit feedback. |
| PL-07 | Start; A; B1; Close; Cancel if still active | An insufficient closed path cannot commit; no zero-length/doubled-back two-vertex closed object. Preserve baseline. |
| PL-08 | Start; Cancel; Start; A; B1; Finish | Cancellation before the first point does not mutate B. A fresh command works, creating only the expected open 3 mm curve. |
| PL-09 | Start; A; Cancel; Start; C; E; Finish | No residual first point or object from the cancelled command. Fresh curve is C-E only, open, length 3. |
| PL-10 | Start; A; B1; C; wait for preview to appear; Cancel; allow any already-scheduled preview to settle | No native object, hidden node, graph edit, persistent dirty-state change or Undo entry; preview and pending count clear. A late preview must not resurrect the command or commit an object. If the preview cannot be observed, record UNVERIFIED for that assertion. |
| PL-11 | Start; A; B1; C; Finish; issue Finish again without starting another command | First finish makes exactly one open curve, length 7. A second finish must not duplicate that object or reuse the old points; a host-documented repeat may enter a new empty session only. |
| PL-12 | After a successful PL-01 or PL-03, use one existing Undo; then one Redo | Undo restores the baseline model; Redo restores the one equivalent native curve with same ordered geometry/closure. No independent point edits in history. Sentinel and graph unchanged. |
| PL-13 | Repeat PL-05 via actual viewport picks that resolve to the same B1; cancel if finish is refused | Same duplicate safety as numeric path. Record the resolved coordinate pair and pointer/keyboard route; a near miss is not a duplicate test. Do not modify the snapping subsystem. |

A command may use one Finish action for both open and closed creation if closure is separately selected. Do not assume Enter/Esc bindings until mapped to actual controls; when supported, repeat PL-01 with keyboard finish and PL-10 with keyboard cancel while focus belongs to the command. Keep mouse-vs-keyboard host behavior distinct in the record.

## Evidence and acceptance

For every case, record: case ID, source SHA, platform/build, exact control/key/coordinate sequence, baseline/after native object IDs/count and graph state, dirty/history comparison, preview/cancel observation, geometry and measurement method, screenshots or log references, PASS/FAIL/BLOCKED/UNVERIFIED, and discrepancy. On any FAIL preserve the minimal steps and do not alter shared geometry or snapping to make the fixture pass. An accepted valid path must be one independent CAD curve; a collection of committed line objects or hidden graph nodes is not equivalent.

Suggested result row (do not fill with guesses):

| Case | Source SHA | Host/input route | Before/after | Geometry | History/preview | Result | Evidence |
| --- | --- | --- | --- | --- | --- | --- | --- |
| PL-xx | not run | not run | not run | not run | not run | BLOCKED | command host unavailable on audited main |

Baseline result: PL-01 through PL-13 are **BLOCKED / not executed** on the audited main because the node-free Polyline command route is not present. This is a source audit, not a Windows run. No Windows GUI, actual point clicks, command completion/cancellation, geometry output or Undo/Redo has been measured. The fixture is intentionally manual until the real command host can be driven by a supported headless/GUI harness. The existing Check workflow may validate repository build/tests at the PR head (or its merge checkout); it does not execute this GUI fixture and must not be used to mark these cases PASS.

No production source, curve Join node, curve evaluator, snap, command/session infrastructure, serialization, dependencies or CI changes are needed for this fixture. Keep #1061/#1064 open and retain draft status pending integrated command availability and real operation evidence.
