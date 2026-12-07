# Basic affine transform precision

Base: `f19b5ba7308be052fc06a8657c065667c6e0b027` (main). No new dependencies, node IDs, ports, data types or saved formats. Existing cancellation, coordinate limits and geometry validation remain active.

## Coordination

- [#405](https://github.com/07egta/NODES/issues/405) concerns Curve/Surface rather than the Transform category; do not close it here.
- [#896](https://github.com/07egta/NODES/pull/896): local-coordinate nodes, negative Scale/ScaleXyz winding; excluded from production edits here.
- [#979](https://github.com/07egta/NODES/pull/979): engine-level affine mapping performance; no engine edits here.
- [#999](https://github.com/07egta/NODES/pull/999): Orient 3Pt and reversible affine matrices; independent, not a dependency.
- [#300](https://github.com/07egta/NODES/pull/300): existing frame orientation and projections.

## Changes

| Operation | Implementation/verification |
|---|---|
| Rotate 3D | Max-component scaling before normalization supports finite nonzero axes without length overflow/underflow. Reduce the legacy degree angle by full turns; exact coefficients for quadrantal turns. Evaluate the incremental Rodrigues expression using cross products and half-angle sine for the small second-order term. |
| Shear | Fused multiply-add preserves residuals when translation and the shear contribution nearly cancel. Existing world-Z shear semantics and ports remain. |
| Move, Rotate, Scale, Scale NU, Mirror | Analytic graph composition and inverse tests; no production edits to these operations in this PR. |
| Orient | Point and mesh forward/inverse frame contract. Existing right-handed orthonormal frames retained. |
| Mesh normals | Test determinant-positive rotation/shear/scale and reflection winding with the existing vertex-normal node. Mesh has vertices and triangle indices, not stored normal attributes. |
| Rational curves | Test exact NURBS geometry, degree, knots, weights, trimmed domain and sampled analytic positions after rotation/shear/inverse. |

Public references: [Rotate 3D component ports](https://grasshopperdocs.com/components/grasshoppertransform/rotate3D.html) and [RhinoCommon Transform API](https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.transform/). GH's angle input is radians and its Transform output is separate; existing NODES degree input and single geometry output are preserved deliberately. The analytic tests are not a licensed Rhino/Grasshopper runtime comparison. Orient 3Pt, reusable matrix outputs, full Plane/Transform value types, and general exact Surface/B-rep/cage transforms are not delivered by this PR. The generic affine mapper still supports points, curves and meshes.

## Verification

Nine new Rust test functions (five in the existing generative unit tests and four in a category-wide integration suite). The integration suite is isolated from other parallel edits to shared test files. Tests exercise graph wiring, noncommuting operation order, inverse operations, extreme axes (smallest subnormal to maximum finite), full turns, tiny rotations at a distant center, invalid numeric input, exact rational curves, face winding and analytic normals. These Rust tests have been authored, not locally executed.

Independent Python 3.13 transcription of the numerical formulas, seed 20261207, 10,000 random points/centers in [-100000,100000], random axes in [-1,1] and degree angles in [-3600,3600]:

- maximum per-coordinate rotation/inverse error: 2.76486389339e-10 model units;
- maximum radius preservation error: 1.7462298274e-10 model units;
- maximum old/new coordinate difference on these ordinary cases: 1.06228981167e-9 model units;
- six extreme nonzero axis scales and four exact full-turn cases passed;
- for point (1e-8, 2e-8, 3), center (1e9, 0, 0), Z axis, 1e-9 degrees, old formula returned x=0 while incremental formula returned x=1.0000152308360828e-8;
- for x=1e9, z=1e9 and xz=-1-2^-52, fused residual -2.220446049250313e-7 matches a 100-digit Decimal oracle; unfused residual -2.384185791015625e-7.

The independent numerical check does not exercise the Rust compiler, graph, geometry or CI. No native Rust toolchain or GitHub DNS access in the local container. Use the repository CI to verify `cargo fmt --all -- --check`, `cargo check --all-targets --locked`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --all-targets --locked`, and release build. Do not mark compatibility verified or merge until the final head passes required checks.
