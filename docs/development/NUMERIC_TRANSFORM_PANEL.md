# Numeric direct-transform panel — stacked draft

Starting main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. It does not contain the independent CAD scene or the typed direct-edit adapter. This increment is based on #1137 at `0caa7d1e3c7871b680a73eaaf6f4053b95d1d710`, not on an invented main-branch command API. No edits to #1137, #1106 (graph command session), #1124/#1463 (text/CLI command entry), #1134/#1471 (scene and layers), #1128 (workspace), #941 (Gumball), #1094 (construction planes) or their branches. Title/keyword PR search is not an exhaustive inventory.

## Panel contract

The egui panel is a reusable host-facing component; it is not yet wired into the desktop workspace because the independent scene, renderer selection, lock/link policy and command/history host are unmerged. No synthetic selection or hidden graph edits.

- Move = relative world-space XYZ in millimeters. Rotate = explicit world-space pivot, nonzero axis and signed degrees. Scale = explicit pivot, uniform or XYZ factors; 1 means identity. Direct text input accepts finite signed decimals and scientific notation; no silent clamping, no locale comma/fullwidth-number conversion. Input defaults are zero, Z axis and unit scale. The existing direct-edit adapter remains authoritative for geometry and domain validation. No CPlane conversion, axis normalization or matrix implementation is added.
- The host opens the panel with a live Stamp and eligible selection count (1–64); it must capture the exact ordered object IDs, resolve world-space values, verify lock/link/source policy, and change Stamp even on same-count selection replacement, project change, geometry edit, undo or redo.
- Changing text or mode does not compute or modify geometry. Clicking Cancel or a host closing the panel emits no request; stale selection closes the panel without producing a request. Confirm only emits one typed request; it does not mean geometry has been committed. Field errors keep the panel open.
- On confirmation the host must run request.prepare off the UI thread with the captured eligible values and cancellation token. Accept the returned DirectPreview only with the current live stamp and token, verify the exact IDs and policy, then commit the full replacement atomically using existing scene/history APIs. Report errors (including unsupported geometry) without changing the scene. Discard pending requests/results on cancellation. Do not edit a linked source or apply a world-space replacement to an incompatible stored local placement.
- No dependencies, persistence, object IDs, Gumball, CPlane, geometry math, renderer or shared command runner changes. The component alone cannot implement actual desktop selection, commit/undo or asynchronous cancellation; those are explicit integration gates.

## Verification

Five test functions use real existing DirectCommand preparation/acceptance and headless egui pointer input: ordered multi-point translation, pivoted signed rotation, both scale modes, invalid fields and bounds, stale stamp, count mismatch, cancelled preparation/acceptance, duplicate confirmation, Confirm and Cancel button pointer events. The tests exercise adapter payloads rather than a fake scene, and do not claim native document mutations, Undo, Windows operation or a visible integrated toolbar.

Run `cargo test --locked --lib numeric_transform_panel::tests` and the existing Check workflow on the exact candidate. The current tool environment has no cargo/rustc/rustfmt and git DNS resolution fails, so no local Rust build/test/fmt/clippy is claimed. Actual native Windows integration must be checked after dependencies land. Keep Draft; do not merge into the parent or main.
