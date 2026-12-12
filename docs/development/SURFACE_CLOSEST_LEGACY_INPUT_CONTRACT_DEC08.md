# Legacy Surface Closest Point / UV input contract

Base: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.

[Grasshopper component signature](https://grasshopperdocs.com/components/grasshoppersurface/surfaceClosestPoint.html):
Point and Surface inputs; Point, UV Point and Distance outputs.
[RhinoCommon Surface.ClosestPoint](https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.surface/?member=closestpoint-rhino.geometry.point3d-system.double-system.double)
reports U/V and success/failure. Neither reference specifies an equal-minimum winner.

At this base, NODES exposes surface-first, separate `SurfaceClosestPoint` (one point) and
`SurfaceClosestUv` (two normalized numeric items), not the GH three-port contract.
The fixture computes distance independently; it is not a production Distance port.
The point and NURBS UV adapters reuse existing bounded projection routines.
The legacy analytic UV fallback is an approximate grid/pattern search.

## Defect and scope

The plane and NURBS paths validate target coordinates, but other analytic
surfaces enter a fallback whose best distance starts at infinity. NaN never
compares less than infinity, so a NaN target can return (0,0); infinite and
out-of-range finite targets also violate the point adapter's input contract.
The existing engine finite_point predicate has the same finite/absolute <= 1e9
coordinate policy as the surface kernel. Validate at the UV node boundary
before any search, without changing shared helpers or any projection algorithm.

The independent main-based regression covers sloped/reversed frusta (including
both rims), a piecewise-linear folded NURBS surface with asymmetric native knot
spans and distinct competing minima, a bounded plane, malformed/missing input,
all three nonfinite coordinates, positive/negative range overflow, and cancellation.
It compares independent geometric expectations, forward evaluation, and Euclidean
distance. The tie fixture permits either mathematically valid minimizer but requires
the two legacy adapters to be coherent for this deterministic solver.

## Coordination and limitations

- #1001 owns analytic UV recovery and distance adapters. This guard is a separate
  early-validation hunk at the legacy node dispatch; it becomes redundant for
  that analytic path once #1001 is integrated. Do not duplicate its inversion.
- #1119 owns grouped outputs; #1241 is a stacked grouped-output fixture.
- #1294 owns NURBS candidate ranking. No change to it, native domains, spatial
  search, graph routing, B-rep trimming, or general optimization.
- No real Grasshopper runtime oracle, exact native UV equivalence, or global
  optimality claim. Sloped analytic fallback is tested at 2e-6.
- Native Rust toolchain and direct Git checkout unavailable in authoring environment.
  Exact-head Check workflow must establish fmt, Clippy, build and tests.
  Focused command: `cargo test --locked --test surface_closest_legacy_input_contract_dec08`.

Independent JavaScript model of the legacy analytic grid/pattern search (not Rust):
all five frustum fixtures reconstructed the expected point within 4.695e-8.
