# CAD command cancellation lifecycle fixture

Scope: audit and regression only. Draft; do not merge.

## Source / coordination

- Starting main: `ce63f51c848f4d91eea199396165a292f2e11f2d`.
- The main tree and command palette do not yet include the direct CAD command runner or node-free creation UI.
- Reuse #1882 at `502acd19f7e131b6e2d944c8969ac8ed2d0b1853` (staged numeric input panel) and its prerequisites #1463, #1169, #1124, #1106. This is a stacked fixture, not an independent main-ready implementation. At inspection #1882 was 22 ahead / 229 behind the starting main.
- #1881 owns operation-outcome history (including cancelled outcomes and late worker errors); do not implement that history again. Its UI hunks need reconciliation with #1882 and this fixture on integration. #1133 and #1485 own node-free creation / work-plane and scene adapters; #1128 owns the CAD workspace shell. This fixture does not claim those pending features are integrated.
- Existing #1882 tests cover input validation, rewind and basic Escape; the runner already rejects obsolete preview tickets. New fixtures exercise the lifecycle across the UI/runner boundary, without changing production behavior.
- Parent Check run [48063004003](https://github.com/07egta/NODES/actions/runs/48063004003) failed Linux formatting; check, strict Clippy, tests and Windows were skipped. The five exact reported hunks in this UI file are applied on the fixture branch only, in a separate formatting commit.

## Executable fixtures

Run on the candidate branch (after the ordinary repository build dependencies are installed):

```sh
cargo test --bin NODES cancel_fixture_
cargo fmt --all -- --check
cargo check --all-targets
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
```

Use the repository Check workflow as the authoritative hosted validation. The filter covers four tests in `src/app/cad_command_ui.rs`:

| Case | Setup | Expected |
| --- | --- | --- |
| Input prefixes | Line (0–2 accepted arguments), Box (0–4); preexisting Number/control, confirmed Line, pan, unsubmitted entry and nondefault unit | Escape returns no commit result; active kind/args, UI entry, preview, pending/presented, focus, IME and message reset; project equality and serialized bytes unchanged; confirmed history retained, repeat starts with no arguments |
| Pending reply | Line preview request run on a snapshot; retain the reply in a controlled channel until Escape and start of a new Box; deliver both success and error in separate cases | Cancellation flag set; old reply cannot publish a preview or message, cannot alter new Box argument or graph; single-worker slot released on drain |
| Displayed preview | Real Box prepared result delivered via the existing poll path, egui frame presents preview, Escape; next Line has distinct coordinates | Preview tree equals runner result before Escape; both previews removed, no graph/ID consumption or success history on cancel; fresh Line can confirm once with endpoints (-12,7,3) and (-6,7,3) matching the preview |
| Selection | Two distinct eligible ExactBox node IDs; submit first using existing Enter, cancel; start again with second | No argument retained; no automatic acceptance before Enter; second selection is explicit; Escape returns no committed ID and leaves graph intact |

These are headless egui and runner fixtures. Worker responses are deterministically delivered via a channel without sleeps; they do not benchmark worker latency or invoke real OS input. The displayed-preview case exercises the widget path, not pixel comparison or physical GPU presentation. The selection argument case checks the modal boundary; inspection of the application update route shows that the host calls `canvas.select_only(id)` only on `Some(Ok(id))`, not on cancellation. It does not execute a full desktop application selection test.

Cancellation requests cooperative stop; while the old job is still running, a new command can collect input but cannot launch a second worker until the existing slot drains. This preserves the existing one-worker limit. Successful history should not be reset by cancelling another command.

## Windows manual acceptance (not run)

Use a disposable project, not the only copy of a design. Before each case, save a baseline, note current object/selection and undo availability; use distinct coordinates on successive commands.

1. For each currently routed creation command, cancel before first input, after each accepted input, after all input before preview, during calculation (if available), and after preview is visible. Repeat with both Escape and the explicit Cancel button. If IME/popup owns Escape, dismiss that first and use Escape again to cancel the command.
2. Confirm cancellation closes the modal, removes temporary geometry, input/unit/message and all transient source references; existing geometry and selection are unchanged. Verify no cancellation-only undo item, dirty/save change or new object/ID.
3. Reopen, pick a different source (where applicable) and enter new values. No stale input or preview should appear. A late old result must not resurrect the cancelled command. Confirm the new shape once and verify it alone is added and Undo/Redo works.
4. Save a separate copy and compare actual committed object/graph data against the baseline; preserve existing selected objects unless the existing successful-command selection policy applies.
5. Once #1128/#1133/#1485 and the independent scene stack are integrated, repeat in real CAD-only mode with routed native commands (Point/Line/Polyline/Rectangle/Circle/Arc/etc. as actually exposed), including pointer picks, CPlane, selected source curves, layer/scene IDs, and normal CAD object undo. Mark unsupported/unrouted commands not applicable, not passed.

## Limits and handoff

No geometry, command search, registry, persistence, evaluator, native object scene, or command outcome history changes. No local Rust compiler or GitHub network clone was available in the authoring environment; hosted results must be recorded for the exact candidate SHA, and Windows/manual integration still needs execution. Do not count prerequisite CI or a different SHA as a pass. Do not merge automatically.
