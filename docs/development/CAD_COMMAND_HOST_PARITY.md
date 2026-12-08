# CAD command entry and host parity

Refs #1063 and #674. Follow-up to #1106 (head 243369a0e4d61282fd1090e0f62daaa1196d6d43); #797 already merged the application-command search. #700, #807 and #1013 overlap the palette/shortcut work; this change only inserts a launcher in that palette, does not create a third search system or change key bindings.

## Workflow
- Ctrl+Shift+P → 直接モデリング, or Edit → 直接モデリング.
- Type an exact English/Japanese name or stable ID (Line / Box / Move / 直線 / 直方体 / 移動), Enter, then follow the existing typed prompts. Coordinates and lengths are mm. Move needs one preselected B-rep node.
- Preview and confirm explicitly. Esc cancels; empty Enter restarts only the last confirmed kind. History keeps the latest 32 confirmed kinds for the session; it stores no stale selections or arguments. IME composition/commit frames do not trigger Enter or Esc.
- Existing Ctrl+K and Tab remain node search. Existing GUI-only application commands stay GUI-only.

## Offline CLI and mock MCP boundary
Request JSON (version 1):
```json
{"version":1,"command":"cad.line","args":[{"type":"point","value":[1,2,3]},{"type":"point","value":[4,5,6]}]}
```
```sh
nodes-cli cad-preview source.morph request.json
nodes-cli cad-apply source.morph request.json result.morph
```
Preview never writes. Apply requires a distinct explicit .morph destination; an existing destination may be replaced only after successful evaluation by the existing atomic save API. Source and request cannot be destinations. Existing CLI safety policy disallows scripts, imports and other untrusted graph kinds. Cooperative timeout excludes file I/O. Box args: point, length, length, length. Move args: brep_node (native numeric ID), point.

`Invocation::prepare` accepts the same typed args and names for a restricted local headless host; returns a ready `CommandRunner`, not a mutation. A mock MCP host may cancel or explicitly confirm using the original graph/revision. No MCP transport or AI catalog is implemented here. GUI uses the same runner with interactive typed submission. CLI node placement is fixed at [0,0]; geometry results, not presentation, should match for different placements.

## Acceptance and limitations
- Added integration regression: staged GUI-style runner, real CLI subprocess and mock MCP agree on Line graph and curve result at equal placement; preview/cancel, invalid typed args, source preservation, and Undo checked by assertions.
- Added exact Box/Move cross-host regression for volume and position; existing #1106 tests cover stale preview, selection, and geometry. Added a headless egui IME/Escape regression. Real Windows IME, screenshots, terminology audit and toolbar/shortcut integration beyond launcher remain to verify.
- No new geometry algorithm, persistence format, shortcut mapping, AI catalog or MCP transport.
- No local cargo/rustc/rustfmt available, git clone DNS failed; compilation, formatting, strict clippy, test execution and desktop screenshot are not claimed. Draft pending target-SHA CI.

## Follow-up: explicit step contract and keyboard stages
- `Step::unit` exposes canonical millimetres for numeric inputs; `Step::selection_requirement` exposes a single B-rep node requirement. `Step::validate_arg` is used by both the runner and GUI selection gate. Evaluation still verifies exactly one B-rep value. No unit suffix parsing or document unit conversion is claimed; JSON v1 stays unchanged.
- On a wide toolbar (at least 1500 logical pixels), CAD opens the same DirectCad action as Edit and the command palette. Compact windows keep the existing launchers. No shortcut bindings or node-search behavior changed.
- A fresh unmodified Enter can accept an eligible preselection, request a preview, and separately confirm after an earlier rendered preview frame. Pending jobs, key repeat and IME composition/commit cannot advance these stages. Esc remains cancel. A keyboard confirmation cannot happen on the worker's first preview frame.
- Additional regression tests check unit/selection metadata, rejection of disabled/non-B-rep nodes, pending and unpresented preview gates, and repeated/modified Enter. Existing host parity tests remain in place.
- The prerequisite #1124 CI job 146646184589 failed at formatting (Windows skipped). Applied all 42 rustfmt hunks from that exact job to the four affected files in a separate commit. Follow-up source and tests are not locally compiled or executed; exact-head CI and real desktop screenshots remain required.

## Follow-up: registry search and text units

- The command entry searches the same `CommandKind::ALL` registry using exact, prefix and substring ranking in English names, Japanese labels/readings and IDs. Partial matches are advisory: only an exact name or explicit candidate click starts a command. No app-palette, shortcut binding, node search, or AI catalog changes.
- A command requiring a single valid B-rep preselection is visibly disabled when that requirement is not met; typed start and Enter repeat enforce the same guard. The runner still validates evaluated geometry before preview.
- Plain numeric text is mm. Optional case-insensitive mm, cm, m, in, ft suffixes convert each scalar to mm before typed validation. Use comma-separated XYZ when separating a number from its unit with a space (e.g. `1 cm, 20mm, 0.03m`); whitespace-separated XYZ uses attached suffixes. JSON v1 still accepts canonical numeric mm only. There is no document-unit setting change.
- Modified or repeated Enter events cannot activate a focused modal button or advance a command, including frames with both fresh and repeated Enter. Escape and IME guards remain.
- Added registry ranking, unit conversion/range and GUI preselection/key regression tests. The existing real CLI / staged runner / mock MCP Line parity fixture now exercises equivalent mixed-unit interactive text.
- No native scene integration or Windows screenshot claimed; actual CI on the resulting head is still required. The earlier "no unit suffix parsing" limitation above is superseded for interactive text only.


## Named command options (independent stacked follow-up)

The same explicit text request is accepted in the CAD modal and by the existing
CLI preview/apply commands when the request file has a `.cadcmd` extension.
JSON v1 remains unchanged. The grammar is `exact command; key=value; key=value`;
keys are case-insensitive ASCII, independent of translations, in arbitrary
order. All required keys must be present exactly once; unknown keys, partial
names, trailing semicolons, and malformed values are errors. Maximum input is
1024 UTF-8 bytes. The numeric parser and typed runner still enforce existing
units, finite bounds, cross-argument validation, preview and explicit confirm.

| Command | Required options | Example |
| --- | --- | --- |
| Line / 直線 | start, end | `Line; start=0,0,0; end=10mm,0,0` |
| Box / 直方体 | origin, width, depth, height | `Box; height=3cm; origin=0,0,0; width=10; depth=20` |
| Move / 移動 | source, delta | `Move; source=42; delta=1cm,0,0` |

GUI Move requires the explicit source to match the existing valid preselection;
the headless request uses the explicit node ID. A failed batch does not leave a
partially populated session or cancel a pre-existing session. A successful batch
only prepares typed arguments, and still needs a separate preview and confirm.
History records confirmed kinds only. No geometry kernels, native scene, IME
handlers, key bindings, app command palette, persistence codec or MCP transport
are changed by this follow-up.

CLI example: save the Line example as UTF-8 `request.cadcmd` and run
`nodes-cli cad-preview source.morph request.cadcmd`, then optionally
`nodes-cli cad-apply source.morph request.cadcmd result.morph`.
The file extension explicitly selects named text; other extensions continue
to use JSON. The existing path, cancellation, and safe-project policies apply.

Regression fixtures compare named text and JSON through the real CLI, reject
unknown/duplicate/missing options, check failed apply preserves the destination,
check rollback of failed argument batches, and prevent mismatched GUI selection.
Physical Windows IME, native CAD objects, and desktop screenshots remain
unverified. This is a stacked increment, not a complete implementation of
#1063 or #674.
