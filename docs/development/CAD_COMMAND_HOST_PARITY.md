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
