# Intersect component contract audit

Scope: node adapters only; the precision-intersection kernel, generic multi-output evaluator,
GH/GHX import and shared data types are intentionally unchanged. Baseline:
[main 3fcf10c](https://github.com/07egta/NODES/commit/3fcf10c7d256823d7da57dfde5fd212e77a98422).
[Issue #405](https://github.com/07egta/NODES/issues/405) describes remaining Curve/Surface
nodes and requires analytic test cases; [#259](https://github.com/07egta/NODES/issues/259)
tracks kernel precision. The open PRs [#841](https://github.com/07egta/NODES/pull/841)
and [#839](https://github.com/07egta/NODES/pull/839) target other files.

## Mapping (GH1 public component inventory)

All rows below are partial, approximate, or blocked, **not GH-verified**. The public
GH1 index does not list a separate Surface | Surface component; it is included as a
requested NODES operation, not claimed as a verified standard GUID. No GUID or GH2
build is inferred. This is a focused audit, not a replacement for the registry's
machine-readable GH catalog.

| GH component / requested operation | GH inputs → outputs | NODES node(s) | Status / limitation |
| --- | --- | --- | --- |
| [Curve · Curve (CCX)](https://grasshopperdocs.com/components/grasshopperintersect/curveCurve.html) | A, B → P, tA, tB | ExactCurveCurve; ExactCurveCurveParamA; ExactCurveCurveParamB; ExactCurveCurveEventKind | Partial. Numerical candidates from existing bridge. Parameter companions use NODES normalized traversal, not native GH domains. Obvious identical/reversed geometry and positive overlapping straight intervals error. General overlaps, multiple parameters at the same spatial point, tangency completeness and event provenance not certified. |
| [Curve · Plane (PCX)](https://grasshopperdocs.com/components/grasshopperintersect/curvePlane.html) | C, P → P, t, uv | CurvePlaneIntersect (legacy axis); CurvePlaneFramePoints; CurvePlaneFrameParams; CurvePlaneFrameUv | Approximate for smooth curves. Origin and two axes replace typed GH Plane. X is normalized, Y orthogonalized in the input orientation. UV is local model-unit coordinate. On-plane sampled vertices included once per traversal, overlap errors. Frame tolerance 1e-6 model units; legacy axis uses exact equality for sampled vertices. Closest normalized parameter reconstruction must pass residual checks. |
| [Surface · Curve (SCX)](https://grasshopperdocs.com/components/grasshopperintersect/surfaceCurve.html) | S, C → overlap C, P, uv, N, t, T | ExactCurveBrep (B-rep input only) | Blocked for native Surface and full outputs; B-rep point candidates use tessellation and optional analytic refinement. Cannot infer overlap/UV/normals/tangents from point-only bridge. |
| Surface · Surface (requested) | Two surfaces → intersection curves/points | ExactBrepBrep (B-rep values only) | Blocked for native Surface. Certified NURBS exclusion search is not a curve tracer or existence certificate. No invented intersection curve. |
| [Brep · Plane (Sec)](https://grasshopperdocs.com/components/grasshopperintersect/brepPlane.html) | B, P → C, P | BrepPlaneSectionApprox | Approximate: existing display-mesh section, origin + normal. No isolated points or exact section curves. Refuses preview vertices within 1e-6 of section plane because tangent/coplanar topology cannot be classified. |
| [Brep · Brep (BBX)](https://grasshopperdocs.com/components/grasshopperintersect/brepBrep.html) | A, B → C, P | ExactBrepBrep | Partial. Closed solid path returns checked fitted curves or error, no silent mesh fallback on failure. Open sheet path uses mesh approximation. Same Arc input errors; other coincident faces and isolated points are not classified. Empty curves do not certify disjointness. |
| [Brep · Curve (BCX)](https://grasshopperdocs.com/components/grasshopperintersect/brepCurve.html) | B, C → overlap C, P | ExactCurveBrep (C then B) | Approximate; points only. |
| [Mesh · Ray (MeshRay)](https://grasshopperdocs.com/components/grasshopperintersect/meshRay.html) | M, P, D → X (first), H | MeshRayFirst; MeshRayHit; MeshRayHits (legacy all) | Partial. First point ordered by forward distance; miss → empty point list and 0; hit → 1. Origin included. Direction normalized; point tuple stands for vector, numeric 0/1 stands for Boolean. Coplanar ray/triangle overlap is not classified. |

The Curve/Curve tangent indicator is a *candidate* classification only:
0 = nonparallel tangent directions; 1 = parallel tangent directions (sine ≤ 1e-6).
It is not an overlap interval, an existence certificate or a classification at
a kink. Curve/Curve candidate order comes from the unchanged bridge; parameter
companions recover both parameters and reject a candidate list if a residual
exceeds 10 × kernel ABS. The bridge can collapse distinct parameters at the
same point. Re-running companions is an explicit interim approach until the
native multi-output evaluator can preserve intersection event identity.

## Regression and verification

`cargo test --test intersect_component_contracts`

The independent regression fixtures exercise analytic line crossings, multiple
crossings, reverse traversal, isolated parallel endpoint contact, known overlap
diagnostics, plane endpoint and vertex contact from both sides, arbitrary frames
and local UV, empty results, invalid frames/mesh/directions, cancellation,
first versus all ray hits, and preview B-rep section versus unsupported
contact. They are not a substitute for running Rhino/Grasshopper or validating
the numerical search kernel on general tangencies.

No GH executable or captured GH oracle was used. Exact GH1/GH2 GUIDs, native
parameter-domain parity, output data-tree access parity and full category
coverage remain unverified. Rust tests require CI or a local Rust toolchain.


## CCX event-identity follow-up (stacked on #950)

This follow-up stays in the node adapter and uses the existing point-only bridge. It does not
change `kernel_bridge::curve_curve`, NURBS evaluation, B-rep code, the shared value model, or
the multi-output evaluator.

- Positive-length collinear overlap is rejected for any pair of degree-one knot spans, not
  only when both complete inputs are single straight segments. A shared endpoint remains an
  isolated point candidate.
- Parameter companions recheck each degree-one span independently. A point with multiple
  distinct preimages is an error rather than an arbitrary closest-parameter result. Shared
  knot endpoints are coalesced. The two representations of a closed degree-one seam (0 and 1)
  are canonicalized to 0.
- The tangent output remains a diagnostic: 0 means non-parallel tangent directions; 1 means
  parallel directions within the existing angular threshold. It is not proof of tangency,
  does not classify overlaps, and uses one-sided derivatives at endpoints and corners.
- The independent repeated-visit fixture crosses a line at (0,0,0) twice on the second
  polyline (normalized parameters 0.1 and 0.9) and at (1,0,0) once. The active node test
  verifies that parameter companions fail closed on the ambiguous (0,0,0) correspondence.
  An ignored kernel regression expects three event records and deliberately documents the
  current point-only spatial-deduplication gap. Do not unignore it until an event-bearing
  kernel API preserves both operand parameters.
- The uniqueness check is exact for degree-one NURBS spans. It is not a global proof for
  multiple preimages inside one higher-degree knot span, arbitrary nonlinear coincident
  intervals, or every possible periodic/retraced curve. Those cases remain unresolved and
  must not be advertised as complete CCX event parity.

Run the focused suite with:

```sh
cargo test --locked --test intersect_component_contracts
```
