# Plane frame construction audit (follow-up to #1177)

## Scope

This increment is stacked on the reusable frame contract in #1177. It changes only the frame-construction behavior used by the existing `PlaneFromNormal` and `PlaneFromLinePoint` nodes, plus their node descriptions and regression tests.

- No `Value::Plane` or `DataType::Plane` changes.
- No CPlane / WorkPlane changes.
- No Plane-to-Plane conversion changes.
- No graph evaluator, Data Tree, persistence codec, or shared geometry-kernel changes.
- Existing node kinds, input keys, part selector, and Point outputs are preserved. `PlaneFromLinePoint` is the existing three-point constructor (A is origin, B defines +X, P defines the plane); no duplicate serialized node kind is introduced.

## Plane From Normal

1. Normalize the supplied normal using the existing scale-first direction normalization.
2. Select the positive world axis least aligned with the normalized normal (minimum absolute component). Exact ties are resolved X, then Y, then Z.
3. Project that reference axis into the plane and normalize it to obtain X.
4. Set Y = Z × X, then pass the axes through the existing orthonormal frame constructor.

This gives unit, mutually perpendicular axes and X × Y = Z. The reference-axis selection avoids the poorly conditioned world-Z cross product near either Z pole and keeps the exact +Z/-Z conventions at X = +X, Y = +/-Y. It is deterministic but piecewise: a reference-axis change can rotate the in-plane axes at a tie boundary. The exact axis convention of a live Rhino/Grasshopper runtime has not been measured, so this is documented NODES policy rather than a claim of bit-for-bit GH parity.

## Plane From Points

The existing `PlaneFromLinePoint` inputs are treated as ordered points A, B, P:

- Origin = A.
- X guide = B - A.
- Plane guide = P - A.
- Z direction = (B - A) × (P - A), so swapping the side of P reverses the normal.

Both guide vectors are normalized before the collinearity test. The sine of their included angle, |unit(B-A) × unit(P-A)|, must exceed 1e-9. This dimensionless test removes the previous absolute-distance floor that incorrectly rejected valid small-scale triangles. The existing direction floor (1e-12) still rejects directions too small to represent reliably; non-finite points, coincident points, collinear points, and near-collinear points fail explicitly.

The final axes are orthonormalized by the existing frame constructor. Input order and the legacy part selector remain unchanged.

## Regression coverage

- Normals at both poles, near both poles, on each world axis, in positive and negative octants.
- Unit-length axes, pairwise orthogonality, right-handedness, and recovered normal direction.
- Deterministic X/Y orientation at the poles and least-aligned-axis tie policy.
- Three-point construction at scales 1e-4, 1, and 1e4, with an almost-collinear but valid triangle.
- Reversed third-point side, coincident points, collinear and near-collinear points, and non-finite coordinates.
- Existing node-level part outputs and saved graph input contracts are retained.

Run the repository Check workflow on the exact PR head. No local Rust toolchain or live Rhino/Grasshopper oracle is available in this execution environment; CI and native GH behavior must not be inferred from source-only tests.
