# Precision operation increment

Refs #1066, #676, #681, #678 (partial; do not close).

Base: b6adb9e7688104acc1971ac87c617ca8b9fc0699. Open PRs #933 (3D candidate engine), #924 (dimension guides), #969 (sub-mm dimension label), #1094 (construction planes), #1106 (typed CAD command sessions), and #891 (canvas layout/coordinate safety) were checked for scope. This independent main-based PR does not copy unmerged implementations or claim their functionality.

- Status bar: canvas snap state and grid interval; existing command palette and shortcut share the same Boolean. Set interval 1–1024 in canvas units, not physical millimeters. Default off and 24-unit grid remain unchanged. Settings are transient like the original snap flag; .morph is unchanged.
- Node and reroute drag: use Ctrl from the actual primary-button release event, not the final frame modifiers; cancelled/focus-loss gestures cannot snap. Group-band movement is deliberately unchanged; existing node multi-selection semantics remain unchanged.
- Preview View Settings > Precision measurement (world XYZ): enter comma-delimited f64 coordinates, explicitly calculate distance (two points), angle (vertex and two rays), or radius (center and circumference point). Numerical coordinates are not a surface/curve snap or a fitted circle. Read-only, no geometry changes, no persistence. Escape over the live viewport or Clear removes the result. Offscreen results remain in controls; overlay hidden when the preview is stale. Measurements use mm/degrees and scientific notation for small nonzero results.
- Large-coordinate precision remains limited by f64 representable spacing and the existing viewport coordinate bounds. No exact geometry-kernel/picking/camera/constraint changes.

## Automated tests added (not executed locally)
- Real egui RawInput node drag with Ctrl-at-release, off/on state, configurable step, and default/bounded settings.
- Known 3-4-12 diagonal at origin and translated 1e12; tiny 1e-200 radius/angle; opposite rays, invalid and degenerate input.

## Windows desktop verification checklist (not executed)
1. Open a known box in Windows, verify legacy defaults and .morph open/save; toggle via status menu and Ctrl+Shift+G, change interval and inspect dot spacing.
2. Drag a node and reroute with snap on; hold Ctrl at release, then drag normally again. Test Ctrl key-up in the same native input batch, focus loss, and selection/group movement. Verify Undo and high-DPI status readability.
3. Open View Settings > Precision measurement. Enter 0,0,0 and 3,4,12 (13 mm), angle 0,0,0 / 1,0,0 / 0,1,0 (90°), radius 0,0,0 / 0,5,0 (5 mm); repeat with translated and tiny points. Rotate views, switch projection, clear with Escape, confirm saved project is unchanged.
4. Run cargo fmt --all -- --check, cargo check --workspace --all-targets, strict Clippy and cargo test for the actual PR SHA. Record Windows screenshots and latency only after real operation.

## Remaining integration
Integrate #933's snap candidate results as measurement point sources after merge, preserving exact/approximate provenance and session/revision checks; no independent hit-test scan here. CPlane and typed command integration depend on #1094/#1106, bounding-box guides and precision formatting on #924/#969. Area/volume and multiple viewport acceptance still open. No Windows execution or screenshots available in this environment.

## Object-snap integration (stacked on #933)

The measurement PR intentionally carries the exact #933 head `e5b8fce0ffebc6efa52cd8ac36bbcd82b50db244` as a merge parent, not a second implementation. Integrate #933 first, then retest this PR at its actual merge candidate. No camera, selection algorithm, renderer, or geometry analysis is replaced.

Windows native manual protocol (not executed): open a known 3-4-12 mm diagonal; enable 3D object-snap candidates, start **3D上の点を計測**, click the two endpoints, confirm 13 mm and no node-selection change. Repeat with a Ctrl-held release (must not capture), Esc (must cancel), and with a preview-only face candidate (must be refused unless approximate points are explicitly enabled, then result must say 近似). For angle/radius select the corresponding mode and verify 90 degrees / known radius. In a pending measurement, replace the scene or lose focus; the incomplete result must be cancelled. Confirm normal selection resumes after the measurement. Record exact commit, DPI, screenshots and timing; do not claim Windows native execution from headless egui tests.
