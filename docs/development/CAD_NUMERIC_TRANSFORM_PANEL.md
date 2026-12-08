# Numeric direct transform panel — integration pending

Draft stacked on #1137, pinned parent `0caa7d1e3c7871b680a73eaaf6f4053b95d1d710`. Main observed `b6e148016e1a7a6c5827b76f21647addb8bc2685`.
Main lacks independent CAD selection/scene and the direct-edit adapter. #1134 / #1471 / #1863 own scene, effective lock and selection/property integration; #1106 / #1169 own command sessions; #941 owns Gumball. Do not edit or merge those branches or main.

## Component
- `NumericTransformPanel::show` renders Japanese text fields and explicit Preview, Confirm, Cancel; move is relative world-mm XYZ, rotate is world-mm pivot + axis direction + degrees, scale is world-mm pivot + independent positive XYZ factors (uniform scale by equal factors).
- All geometry and range validation comes from #1137's existing `prepare_direct` / `DirectPreview::accept`. No new transformation equations, geometry types, CPlane, Gumball or persistent schema.
- Only the disposable panel draft and immutable preview are changed. A changed input, mode, stale stamp, cancel or Escape invalidates the preview; confirm releases one replacement, not a project mutation. No implicit conversion, no direct source graph edits.
- The adapter accepts ordered batches of up to 64 shapes; unsupported types and invalid data fail as a whole. Confirm remains unavailable until a successful preview. Caller supplies its cooperative cancellation callback. Explicit preview currently computes synchronously; do not claim frame responsiveness for large geometry.

## Host integration gate
This is a reusable egui component and not yet a launched native CAD workspace command. Once #1134, #1137 and command/selection integration land, the host must provide stable ordered object IDs, world-frame values, document/revision/selection/lock stamp, effective lock and source-link checks, preview overlay cleanup, and one atomic History/Project checkpoint. Recheck stamp and IDs at commit, handle host failure visibly, avoid double-applying placement when converting between local and world values, and discard on document replacement. Do not treat a node selection as an independent CAD-object selection. Do not claim Undo/Redo, native picking, CPlane-local coordinate input, real Windows operation, or persistent scene integration until verified.

## Regression fixtures
`cargo test --locked --lib numeric_transform_panel` runs five functions: numeric two-point translation; pivoted negative rotation and nonuniform scaling; malformed/nonfinite/bounds/empty/oversized inputs; stale revision/cancellation/one-shot confirmation; actual headless egui pointer preview, confirm and cancel. `cargo test --locked --test direct_edit` covers existing adapter geometry. Actual Windows acceptance still requires launch from native workspace, 1/2/64 IDs, effective locks, source links, undo/redo, document switch, input and Escape, world/local placement, and screenshot evidence. No local Rust toolchain or GitHub clone access; source reviewed but tests not executed locally.

The branch uses the existing Check push trigger for exact source SHA (develop/**); distinguish it from pull_request synthetic merge runs. Keep Draft until exact source CI and the host integration gates are satisfied.
