# HiDPI canvas coordinate audit (2026-12-08)

Base: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`. Test-only independent increment; does not modify application, renderer, 3D camera, port UI, project model, settings or workflows.

## Source findings

- `src/canvas.rs:308–314`: drawing and hit testing use egui logical points, canvas rectangle origin, project pan and graph zoom. Native DPI and app scale are not graph zoom. Do not multiply pointer positions by DPI inside GraphCanvas.
- `src/canvas.rs:959–962, 1015–1039, 2933–2938`: current canvas rectangle is captured before graph zoom; wheel/pinch anchor uses the current pointer. Existing pure zoom-anchor test is single-scale.
- `src/app.rs:410–415` and `src/getting_started.rs:64–74`: application scale uses egui zoom_factor; drag edits commit on release. `src/startup.rs:166–185` delegates window size and DPI handling to eframe; native initial sizes are logical points.
- **Open risk, not a reproduced native failure:** `src/app.rs:1250–1282, 1341–1344, 4470–4515`: shelf placement and keyboard palette anchor can consult last_rect before center_panel has rendered this frame. On DPI or window-layout changes that rectangle may describe the previous coordinate space. Geometry file drops at 4596–4603 occur after center_panel. Audit a same-frame shelf release or Tab during a resize/DPI transition; if reproduced, defer positional placement/anchor resolution to current canvas layout, coordinated with #1014 (chrome) and #834 (shelf). Do not apply a second DPI multiplier.
- #997 owns captured drag/selection; #1014 owns DPI-responsive chrome; #834 owns shelf; #1115/#884/#1007 own port/wire behavior. No product change or duplicate implementation in this PR.

## Automated fixtures

- Real GraphCanvas through egui RawInput: 100/125/150/200/100% native scale, two app scales (100/125%), two graph zooms (80/120%). Same context, different logical window sizes. Verify actual painted header bounds, pixel-rounded click against independent expected world location, selected node ID, unchanged node position and camera. 20 configurations.
- Zoom anchor arithmetic through production zoom_about/to_screen at four native scales, two app scales, two anchor locations and normal/saturated zoom cases (64 checks). Error must be less than one physical pixel. This exercises the transform, not native wheel delivery.
- Existing Check workflow runs Rust formatting, check, strict Clippy, and all-target tests. Only claim CI success for the new exact PR head. The fixtures cannot validate OS event translation, physical raster output, or real monitor transition behavior.

## Windows manual acceptance (not yet executed)

Record NODES commit, Windows build, monitor resolution and arrangement, native scale, app scale, canvas zoom, action, screenshot or recording, click error in physical pixels, and result. Use an isolated settings profile or record and restore settings. Do not modify actual project files.

| Native scale | Node header/empty area | Port and numeric field | Wheel cursor and keyboard center | Window chrome and shelf | Evidence |
| --- | --- | --- | --- | --- | --- |
| 100% | pending | pending | pending | pending | pending |
| 125% | pending | pending | pending | pending | pending |
| 150% | pending | pending | pending | pending | pending |
| 200% | pending | pending | pending | pending | pending |

Repeat with app scale 100% and 125%, graph zoom 80/100/120%, window restored/maximized, and monitors arranged both left and right (including negative desktop coordinates). Move the window across mixed-DPI pairs in both directions; click the same visible header immediately after the scale change and again after settling. Test release during shelf drag and Tab while crossing the boundary, numeric editor and single-output port click, wheel pointer anchor, +/- center anchor, and inactive canvas areas. Confirm no unsolicited node displacement, pan jump, selection or persistent settings change. For zoom, a stationary marker should remain within one physical pixel of the anchor unless a documented pan boundary prevents it. Record screenshots plus actual input positions in client coordinates; never substitute synthetic tests for this matrix.

## Status

Source audit complete for the listed paths; native Windows reproduction, physical DPI validation and new-head CI are not claimed at authoring time. No production fix or merge performed.
