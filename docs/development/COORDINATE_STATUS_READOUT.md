# Coordinate status readout: staged integration and acceptance

## Scope
A read-only viewport status line shows existing CPlane cursor and 3D object-snap information. This child PR changes display only. It uses #1171's existing grid.probe, Plane::to_local/height, and ranked snap hit; no changes to geometry, snap maths, measurement, persistence or unit settings. W XYZ uses the winning snap location, otherwise the CPlane probe, otherwise "未確定". CPlane U,V,H is projected only if the active plane and valid position exist. Snap status distinguishes OFF, Ctrl bypass, enabled without a winner, and exact or approximate winners.

The status projector rejects nonfinite values and retains no previous-frame location. This is not an alternative object-snap engine, command runner, or global graph status bar.

## Dependency and overlap
- Audited main 7d44a8f736e82c39f534561ed6067e5a94395474 on 2026-12-09.
- Child base: Draft #1171 at 9d6fd5822d7ab83362186811c138ecb47d24f68d (114 commits behind audited main). This PR cannot safely target main independently.
- #933 owns snap maths; #1094 work planes; #1132 measurements; #1845 operation status strip; #1661 metric status. No changes to those owners.
- Files: src/viewport/coordinate_status.rs, src/viewport.rs, src/viewport/grid.rs and this handoff.

## Regression fixtures
1. Valid W XYZ, CPlane U,V,H and exact snap.
2. Position unresolved; no prior value reused.
3. View changes and a missing projection invalidate the label; subsequent position is fresh.
4. Snap OFF, Ctrl bypass, ON no-hit, exact intersection and approximate face labels.
5. No active plane means local coordinates unavailable, including when a world snap exists.
6. Invalid nonfinite coordinates and tiny valid values are handled without false rounding.

Focused command: cargo test --locked --bin NODES coordinate_status_
Full gates: cargo fmt --all -- --check; cargo check --all-targets --locked; cargo clippy --all-targets --locked -- -D warnings; cargo test --all-targets --locked.

## Open acceptance
Windows physical acceptance is pending: XY/XZ/YZ and rotated planes, perspective and orthographic cameras, mouse exit, drag/focus loss, no-hit/occlusion, Ctrl bypass, snap disabled, and viewport resizing/DPI. Confirm the lower readout does not overlap existing viewport warnings. The line is a viewport readout, not yet wired to the shared application statusbar. The baseline parent is stale; integrate prerequisites, reconcile with current main and verify exact-head CI before merging. Keep Draft.
