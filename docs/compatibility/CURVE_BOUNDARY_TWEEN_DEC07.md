# Curve and boundary compatibility — 2026-12-07
Base: db4e2d07ffa13e790e50d19e52a29ba082d2fdcd.

Refs #405, #690, #692, #662 (partial; keep open pending integration and acceptance tests).

## Ownership and public contracts
- #886 covers native-domain curve evaluation, tangent/torsion/frames and surface refinements; #1001 surface projection/analysis; #989 UV directions; #1020 native UV evaluation; #950 intersection component adapters. Their unmerged work is not part of this change.
- #612 improves two-curve tween endpoint identity. The new multi-section adapter delegates its two-section path to the existing CurveTween adapter.
- #988/#993 edit existing curve operations, #992 covers exact rounded primitives, and #1070 covers multi-sided patch. Do not duplicate those algorithms.
- #948 adds a registry ID lock; reconcile the appended IDs and regenerate that lock after integration if needed.
- GH2 specifications: https://www.rhino3d.com/docs/grasshopper2/specs/
- Curve Fillet, Curve Side, Extremes: https://grasshopperdocs.com/addons/grasshopper-curve.html
- Surface Frames and Boundary Surfaces: https://grasshopperdocs.com/addons/grasshopper-surface.html
- Public two-curve semantics: https://grasshopperdocs.com/components/grasshoppercurve/tweenCurve.html
- Boundary Surfaces is planar: https://grasshopperdocs.com/components/grasshoppersurface/boundarySurfaces.html
- GH Curve Project onto Brep is different from the arbitrary-plane orthogonal projection requested by #690: https://grasshopperdocs.com/components/grasshoppercurve/project.html

## Delivered adapter scope
| Node | Contract / limitation |
| --- | --- |
| CurveProjectToPlane | Orthogonal affine projection onto a plane defined by three noncollinear points. Preserves analytic/NURBS geometry through existing affine API; rejects point-degenerate results. |
| CurveSplitAtCurve | Split open degree-one paths at isolated segment intersections; preserve exact subcurve parameters and orientation. Reject overlaps; higher-order and closed inputs are not certified/supported. |
| CurveTweenThrough | Explicit increasing section keys from 0 to 1. Three or more sections interpolate corresponding resampled points using nonuniform cubic Hermite derivatives; exact input identity at keys. Two sections delegate to legacy CurveTween. Closed sections retain input traversal/seam, not automatic alignment. Interior sections are sampled approximations, not exact NURBS. |
| BoundarySurfaces | Coplanar closed polygon loops with containment parity, holes, islands and separate outer regions; arbitrary input order and winding. Existing planar B-rep patch API. Reject touching/intersecting and nonplanar loops. Curved boundaries and nonplanar fallback are not delivered. |
| CurveExtremeInDirection | Global min/max candidates from endpoints and analytic rational-quadratic derivative roots on existing Bezier decomposition. Direction vector and scalar mode replace plane and separate outputs. Higher-degree extrema not supported. |
| CurveSideInPlane | Signed nearest-segment classification in explicit plane: -1 left, 0 coincident, +1 right; orientation-aware and rejects ambiguous side. Restricted to degree-one curves. |
| CurveFilletAtParameter | Selected corner of an open degree-one path; exact radius circular arc composed into rational quadratic NURBS using existing arc API. Reject infeasible radii, ties and degenerate corners. No arbitrary smooth-curve or closed seam fillets. |

All seven IDs are appended without reordering old IDs. Only node metadata and adapters change; no common geometry kernel, evaluator, persistence format, or multi-output infrastructure edits. New ports use existing value types, and multi-output GH contracts remain partial.

## Evidence and limits
Eight Rust regression tests authored across curve_geometry_tests and gh_curve_surface_tests: rational split, plane projection, extrema, side, radius/curvature/arc length/reversal, nonuniform tween and legacy path, tilted boundary area with holes/islands, and registration/access/serde. Analytic reference values include a radius-2 quarter fillet (length 16 + pi, curvature 0.5), and tilted boundary area 77 * sqrt(2).
Independent numerical sanity check: 2,000 random rational scalar quadratics, 4,097 uniformly spaced probes each, seed 405690662, weights 1e-4 to 1, no sampled range violation. This is not execution of Rust or certification of the general extrema algorithm.

No local cargo/rustc/rustfmt or direct repository checkout available. GitHub CI must check formatting, compile, Clippy and run tests; no claim of passing Rust tests or real Grasshopper parity. Actual STL export and periodic surfaces/singularities were not validated. Further work: higher-order and closed curve intersection splitting, curved/nonplanar boundaries, general fillets, periodic/singular surface frames and direction handling, complete GH ports, and exact continuous NURBS multi-section interpolation. Keep issues open.

## Follow-up audit (2026-12-07)
- The former Check run 47838602876 failed at rustfmt; check, strict Clippy and tests were skipped. Commit 66abc21b4a1d4e8f4287de12466619412bee701b applies all 32 formatter hunks from the Linux log.
- Boundary regions now explicitly normalize outer loops counter-clockwise and holes clockwise, matching the existing Region2 contract; plane orientation prefers +Z, then +Y, then +X. Added a reordered/reversed tilted-hole signed-area oracle.
- Split now deduplicates normalized parameters before charging the output-piece budget, preserving exact endpoints and counting repeated cutter visits once. Added an analytic repeated-contact regression. These follow-up changes still require Rust CI.
