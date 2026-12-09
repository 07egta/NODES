# Normal CAD command cancellation — integration acceptance fixture

**Draft, do not merge.** Start main `ce63f51c848f4d91eea199396165a292f2e11f2d`.
Stacked on #1169 head `fa385babe53764ead0f6a329b6abef16c8761c25` (#1124 / #1106).
No changes to production code, geometry, search, scene, history, persistence or dependencies.

## Source and coverage boundary

- [Pinned main lib.rs](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/lib.rs): no cad_command module.
  Both src/cad_command.rs and src/app/cad_command_ui.rs return 404 at that SHA.
- #1128 is the unmerged CAD workspace shell, #1134 the independent object scene,
  #1133 the node-free creation adapters, and #1485 the native scene/work-plane
  integration; their descriptions explicitly leave ordinary GUI routing open.
- [Existing runner](https://github.com/07egta/NODES/blob/fa385babe53764ead0f6a329b6abef16c8761c25/src/cad_command.rs#L274-L496)
  stages Line, Box, MoveBrep in a private graph candidate. Cancel drops the active
  session, acceptance is bound to the ticket and originating snapshot, and
  confirmation is the only graph replacement. It is not native object creation.
- [Existing UI](https://github.com/07egta/NODES/blob/fa385babe53764ead0f6a329b6abef16c8761c25/src/app/cad_command_ui.rs#L107-L197)
  clears entry, focus/IME flags and preview; cooperative cancellation retains
  the old job until it drains. That does not prove desktop display or native
  selection behavior.
- #1106/#1169 already cover single cancel, stale replies, Back, and Escape.
  #1881 owns outcome history and its own GUI cancellation fixtures; #1691 owns
  Polyline-specific stages; #1696 owns Arc-specific geometry. This increment
  tests cross-command contamination, every input boundary, stale success AND
  stale error, and explicit reselection of a different source. No duplicate
  implementation and no edits to these PR branches.

## Automated runner fixture (prerequisite only)

`cargo test --locked --test cad_command_cancel_isolation`

Three integration tests, using the public runner and evaluator:
1. Line/Box: cancel before every next input and after the last input (3 + 5
   boundaries), twice; nonempty Project equality, next ID, confirmed history,
   no pending/ready result and fresh repeat.
2. Cancel pending Line; start Box with different arguments and ticket. Deliver
   old success and old error without sleep; reject both, keep new arguments and
   pending state. Cancel ready Box and compare later confirmation against a
   clean control runner.
3. MoveBrep: two real B-rep sources; cancel after selecting A, then cancel
   pending movement of A. Re-enter with B; require a new source argument,
   reject old reply, preserve original graph before confirmation; expected
   new minimum X = 50 - 2/2 + 7 = 56 mm. This checks a staged source argument,
   NOT GUI selection state.

Authored; Rust compile/format/test not executed locally (no Rust toolchain and
direct GitHub git DNS unavailable). CI status is recorded against the PR head
in the PR conversation, not inferred from the parent.

## Native CAD GUI fixture (all BLOCKED on pinned main)

Run on an integrated Windows build with an actual independent CAD scene, not
the graph-backed modal, fake preview, or sketch/node editor. Record exact
application SHA, OS, command ID and supported input/confirmation route. Skip
unsupported routes as BLOCKED with reason, never PASS. Use only implemented
command variants. Line/Box coordinates below are test inputs, not new
geometry or selection policy. Extend the same matrix to all other integrated
staged creation commands using their existing supported inputs.

Setup: use a disposable saved project with two pre-existing independent
objects A and B (distinct IDs, layer/attributes, geometry), select A using
the actual UI, and record selection IDs, object IDs/shape/attribute snapshot,
node graph, history position (Undo and Redo), dirty/save indicator and saved
file SHA-256. Keep a copy of the baseline file. Repeat with an already-dirty
project and a nonempty Redo stack when supported. Do not checkpoint or save
between baseline and cancellation; save a separate copy after observation if
needed. No work on an actual user's project.

| ID | Actual input and cancellation stage | Independent expected observation |
|---|---|---|
| C01 | Start Line, cancel before any point. | No preview, inputs, new objects or history entries; baseline unchanged. |
| C02 | Line first point (101,102,103); type but do not submit second point (111,112,113); Esc when no IME composition. | Accepted and unsubmitted input both discarded; native selection and source data unchanged. |
| C03 | Line second point submitted; cancel before explicit final confirmation, if separate. | No committed line or hidden graph nodes; fresh next command. |
| C04 | Box: base center (201,202,203), width 7, depth 11; cancel at each stage including last input before confirmation. | Each stage restores baseline; no partial solid or temporary scene entry. |
| C05 | Start a slow supported preview; cancel while pending; start another supported command; deliver old success/error where a deterministic host test seam exists. | Neither old geometry nor error attaches to new command; no stale confirmation possible. Actual GUI slow job attempt plus deterministic seam are separate evidence. |
| C06 | Cancel after preview visibly rendered but before confirm (Line/Box or supported equivalent). | Preview overlay/cache removed on next render, original scene remains visible; no object inserted. |
| C07 | Cancel with the visible cancel button, if exposed; repeat Esc while idle. | Same cancellation contract; idle Escape must follow its existing selection policy, not resurrect the cancelled session. |
| C08 | After C02 or C04, immediately start a different creation command; enter only its first input. | New command starts at step one, no prior coordinates/text/lengths; no ghost preview. |
| C09 | After cancel, explicitly complete a new Line from (1,2,3) to (4,6,3). | Exactly one independent object with these endpoints, length 5 mm, and one appropriate undoable transaction; no stale objects, graph additions, or old input. |
| C10 | A selected before creation; capture B as a temporary reference only if the current creation command supports it; cancel then explicitly choose a new reference. | Original pre-command selection preserved according to documented host policy; temporary reference IDs removed and never reused implicitly. No claim for unavailable selection/reference routes. |
| C11 | After previous confirmed operation, cancel a new creation; invoke supported Repeat. | Repeat follows last successful command according to existing policy, not cancelled command; requires fresh inputs. |
| C12 | After cancellation, use Undo then Redo on the previous confirmed operation, if available; compare saved/reopened separate copy. | No phantom undo step; object/graph/attribute data match expected previous real edit; no cancelled geometry on reload. |
| C13 | Cancel with text IME active; end composition then cancel command. | Respect existing IME Escape ownership; actual command cancellation clears composition-related stale text. Do not treat IME-only Escape as command cancellation. |

For selection, record actual pre-command policy; do not globally deselect or
invent a new selection policy. If a command legitimately modifies selection
only upon final commit, cancel must preserve the pre-command set. If the
existing host intentionally changes selection during staging, verify the
documented rollback rule and explicitly distinguish temporary references
from persistent user selection. C07 idle Escape is deliberately evaluated
separately. Do not fake timing by asserting a sleep interval.

## Receipt and acceptance

Record per case: app SHA, platform, command variant, start/stage/cancel route,
before/after screenshots, input/pending/preview observation, native object
and graph comparison, selection IDs, history/dirty state, result
PASS / FAIL / BLOCKED / UNVERIFIED, and evidence path. For C05 attach
old/new ticket and delivery order when the seam exists. Screenshots alone
cannot verify saved data, selection IDs or hidden graph changes. Compare
semantic document snapshots and use file hashes only for unchanged on-disk
bytes. Reuse the receipt approach of #1479 when integrated.

C01–C13 are BLOCKED on the pinned main. Native Windows observations, actual
selection/preview cleanup, and save/Undo/Redo behavior remain unverified.
Do not infer native acceptance from a graph runner test or a general CI pass.
Retarget/revalidate only after the prerequisite stack and native command host
are integrated; no main merge or prerequisite branch edits from this PR.
