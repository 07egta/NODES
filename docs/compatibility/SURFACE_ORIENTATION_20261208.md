# Surface orientation and UV transformation audit (2026-12-08)

## Scope and boundaries

This audit coordinates the exact UV-direction edit in PR #989 with the typed Flip/Transpose adapters and analytic fixtures in PR #1454. The pinned base for PR #1454 is `29305e2b9b9015ac1143966cab004438eed03623`.

No edits are made to `src/surface_kernel.rs`, the NURBS kernel implementation, B-rep topology, or Surface Curvature implementation. The UV reverse adapter in #989 works through the existing validated `Surface::exact_form` / `Surface::from_exact_form` boundary. The typed outputs in #1454 reuse existing `Surface::transposed`, `Surface::normal`, and `exact_form`.

## Parameter-map contract

For a regular surface `S(u,v)`, the normal is oriented by `S_u × S_v`. A UV edit is a reparameterization, not a geometric reflection: every output point must lie on the same surface locus.

| Operation | Parameter map for the output | Tangent signs / order | Normal |
|---|---|---|---|
| Reverse U | `S'(u,v) = S(1-u,v)` | `S'_u = -S_u`, `S'_v = S_v` | Reverses |
| Reverse V | `S'(u,v) = S(u,1-v)` | `S'_u = S_u`, `S'_v = -S_v` | Reverses |
| Reverse U and V | `S'(u,v) = S(1-u,1-v)` | Both tangents reverse | Preserved |
| Swap U/V | `S'(u,v) = S(v,u)` | Tangents exchange | Reverses |
| Flip without guide | Implemented by exact U/V transpose | Tangents exchange | Reverses |
| Flip with guide | Compare center normals; transpose only when their dot product is negative | Same as transpose when changed | Aligned to the selected guide orientation |

The sign rule follows from the determinant of the 2D parameter-map Jacobian. It is independent of surface position and does not require changing control-point coordinates in world space.

## Implementation observations

- `SurfaceReverseUv` accepts exact 0/1 flags only. A no-op returns the original surface. Plane reversal updates the origin and negates the selected basis vector. Open clamped NURBS reversal reverses the selected control-grid axis and corresponding knot sequence, including rational weights.
- Reversed knot spans are checked for non-finite, collapsed, or materially changed positive intervals. Unsupported periodic/closed NURBS and unsupported analytic surface variants are rejected rather than sampled.
- `Surface::transposed` swaps the NURBS control grid, degrees, and knot vectors, or swaps the plane basis vectors. The typed Transpose result reports the resulting native intervals; public surface evaluation remains normalized to [0,1].
- The optional-guide Flip implementation samples both normals at normalized chart center (0.5, 0.5). A near-perpendicular comparison (absolute dot <= 1e-12) is rejected as ambiguous. This is a documented local policy, not a verified claim about the Rhino/Grasshopper guide-matching algorithm.
- Arbitrary trimmed B-rep faces, trim-loop orientation, periodic seam reorientation, and graph-level typed S/R or S/U/V multi-ports are not claimed as complete.

## Analytic regression coverage

- PR #989, `surface_reverse_uv_preserves_points_tangents_and_orientation`: plane and weighted rational NURBS with non-unit/nonuniform knot ranges; all four flag combinations; point, both first derivatives, and normal at a 5 x 4 normalized UV grid. This checks the reparameterization identities and normal parity.
- PR #989 also checks invalid flags, missing inputs, cancellation, no-op behavior, and refusal of periodic/unsupported geometry. The knot helper fixtures check repeated knots, non-unit bounds, and binary64 span-collapse rejection.
- PR #1454 checks exact rational transpose against an independent formula, native U/V interval swapping, derivative exchange, plane locus and normal reversal, guide alignment/opposition/ambiguity, double application, and signed mean/Gaussian curvature behavior on an analytic saddle.
- Curvature is used only as an independent read-only oracle in tests; no curvature implementation is changed.

## Compatibility and verification limits

The public GH1 catalog lists Flip outputs as S/R and Transpose Surface outputs as S/U/V. The current PR #1454 typed results are node-local Rust APIs, not registered graph Values or persisted graph ports. PR #989 registers the UV reverse node separately. No Rhino/Grasshopper runtime comparison has been performed, so exact GH1/GH2 behavior beyond the public signatures remains unverified.

Keep both pull requests in Draft until the exact current heads pass the repository's Windows and Linux Check workflows, including formatting, all-target check, strict Clippy, and all-target tests. Do not merge either PR or close the parent compatibility issue based on authored fixtures alone.
