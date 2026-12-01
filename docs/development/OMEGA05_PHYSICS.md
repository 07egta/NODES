# Ω05 — Physics and form finding

## Implemented in this change

- The existing XPBD distance API remains available. The generalized scalar-goal API supports hard/soft distance, tension-only cable (unilateral multiplier), three-point cosine angle, triangle area, and signed tetrahedral volume.
- The new `PhysXpbdCloth` node replays from the input mesh to a requested frame. It preserves topology, uses original edge and area rest values, supports fixed boundary/nearest anchor points, gravity, damping, floor and simple tangential floor friction.
- Finite validation, size/work bounds, cancellation, and atomic per-frame state commits are mandatory. Unit tests cover fixed points, unilateral cables, angle/area/volume, replay, malformed geometry, cancellation.
- The frame count can be changed to inspect a computed intermediate shape using existing mesh preview. This is not persistent or real-time playback.
- This is a membrane model, not a full cloth/solid simulator. Angle and volume goals are kernel APIs, not separately registered nodes. No bending, deformable self-contact, arbitrary collider, rigid world or GPU backend is implemented here. Constraint satisfaction is iterative; hard constraints may remain inconsistent, especially with conflicting anchors/floor. It is not engineering-certified structural analysis.

## Dependency and integration plan (not yet implemented)

- [Rapier](https://github.com/dimforge/rapier), Apache-2.0: independent rigid-body world, joints, friction, contact, damping and CCD. Evaluate `rapier3d-f64` for CAD unit scale, MSRV 1.88 and matching Parry versions; pin compatible versions and regenerate Cargo.lock in a Rust-enabled environment.
- [Parry](https://github.com/dimforge/parry), Apache-2.0: collider queries, broad phase and contact candidates. Keep collision geometry distinct from render mesh; include transforms, margins and explicit error paths. Prefer the Rapier-compatible Parry version.
- [PositionBasedDynamics](https://github.com/InteractiveComputerGraphics/PositionBasedDynamics), MIT: reference coverage for dihedral bending, shape matching, FEM/strain, contact and XPBD. This change uses independent scalar gradient formulas; it does not copy upstream C++ code. Future ports must preserve upstream notices and attribution.
- Do not put rigid-body handles inside the graph's geometry value type. A bounded session API should own body/constraint handles and publish immutable per-frame geometry snapshots.
- Next: persistent start/pause/reset/step and cancellation; separate goal-builder/solver nodes with diagnostics; actual cloth bending, self-contact and particle collisions; rigid body integration, placement and broad-phase acceleration; deterministic CPU reference vs optional GPU implementation.
- GPU only after profiling: parallel constraint coloring or Jacobi with explicit reduction, CPU fallback, numerical tolerance and cancellation tests. No graphics adapter should be required for the CPU solver.
- CI gates: cargo fmt, cargo check/test with the workspace lockfile, deterministic replay, malformed inputs, cancellation, fixed points, bounded work, analytic convergence, and Windows viewport smoke test.

## Validation status

The changes were authored through GitHub's connector; the authoring environment did not have rustc/cargo or direct Git network access. Tests are added but not locally executed; do not merge before compilation and test evidence.
