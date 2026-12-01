# Architecture Ω03 — analytic curve jets (first slice)

## Audit and provenance

Base NODES commit: `220d0c30b52ae1900881662f07766599eca42dcd`. Existing curve evaluator implements
point / first / second derivative with one-sided knot handling; the surface
kernel has second derivatives and explicitly distinguishes tessellation.
The SolidCraft-derived sc-geom and sc-kernel plus local truck forks are
already present. This patch does not change the existing derivative API or
replace Boolean/intersection algorithms.

Reference snapshots (Git commits, not floating branch dependencies):
- [NVIDIA USD BRep](https://github.com/NVIDIA-Omniverse/usd-brep/tree/9701dd0cf4b8f4fe379290b3032e9407deb220df):
  `source/SMLib/src/SmNurbsCrv.cpp` (sm_CrvRationalBasisDerivs, sm_CrvDerivs),
  `source/SMLib/inc/SmNurbsCrv.h`. Apache-2.0.
- [solidcore](https://github.com/tangency-labs/solidcore/tree/4f64765fd6b8e0e5f3cc570a88c88bd312cb940e):
  `crates/solidcore/src/nurbs/nurbs_crv.rs`, rational_basis_derivs_into,
  crv_derivs_into, MAX_DERIV and UB-33 regression. Apache-2.0.
- [SolidCraft](https://github.com/tangency-labs/solidcraft/tree/d06bf42745543a0ab7bf04b8059cc5fc62fa4f58):
  existing imported architecture comparison target (no source copied here).
- [Monstertruck](https://github.com/virtualritz/monstertruck/tree/467ac2f50bdca4dd75c6f3d220909443d8853d04):
  NURBS and intersection comparison target (no source copied here).

Modification: adapt the rational quotient recurrence and the inclusive
order bound from the cited SMLib / solidcore implementations to the NODES
local homogeneous de Boor evaluator, rather than import the complete
dependency graph. Use six rows, explicit side selection, locally centered
control points, finite checks, and normalized traversal chain rule.
The existing NODES spline representation, degree limit and weight policy
remain unchanged. No new dependencies.

## NOTICE — adapted material

solidcore: Copyright (c) 2026 The solidcore contributors.

USD BRep is Copyright (c) 2020-2026, NVIDIA CORPORATION & AFFILIATES. All
rights reserved. NVIDIA-authored portions of this product are licensed under
the Apache License, Version 2.0, except where otherwise noted.

Upstream source SPDX: Copyright (c) 2026 NVIDIA CORPORATION & AFFILIATES.
All rights reserved. Apache-2.0. solidcore's NOTICE identifies its upstream
SMLib/SM_API baseline as v1.0.1 commit 3fd5b95. Only the above mathematical
recurrence and derivative-bound design are adapted, not other third-party
components. See upstream NOTICE and root Apache-2.0 license.

## Numerical contract

- Analytic formula evaluated in f64, **not** symbolic/exact arithmetic and
  not a certified interval enclosure; never calls a display mesh.
- Supports derivative orders 0 through 5 including rational derivatives
  above the polynomial degree. Interior knot derivatives are explicitly
  one-sided, not evidence of differentiability across the knot.
- Natural or trimmed endpoints use inward derivatives; reversal exchanges
  sides. Periodic seam agreement depends on actual continuity.
- Refuses invalid parameters, excessive order and non-finite intermediate
  arithmetic. Finite results are not claimed to meet a universal error bound.
- Existing callers continue using the established order-two path until
  parity, benchmarks and integration are verified.

## Tests

Eight unit regressions: fifth derivative of t^5, rational linear formula,
knot and reversed trim sides, native/normalized parameter scaling,
periodic seam, translation/scale, helix parity, invalid input.
Run `cargo test -p nodes --lib curve_geometry::high_order::tests`.
Local Rust compiler unavailable in authoring environment; CI required.
No speed improvement or full SolidCraft numerical parity is asserted.

## Remaining milestones

| Capability | Status |
|---|---|
| Curve high-order derivatives | first implementation slice |
| Surface high-order mixed partial derivatives | pending |
| Curve/curve, curve/surface and surface/surface exact-representation intersection | pending; audit actual native and mesh paths before replacement |
| Tangent/overlap/singular contacts, periodic and trimmed surfaces | pending |
| Global closest-point proof, adaptive tolerances and interval subdivision | pending |
| Boolean/B-rep validation | separate ongoing PRs; no merger in this slice |
| Independent reference goldens and release benchmarks | pending |

Do not label a mesh result as an exact B-rep result. For general
intersection, seed generation and numerical correction are separate from
certifying completeness; missing roots must not be reported as an empty
certified intersection. Use source-residual validation, trim containment,
seam-aware tracking, and an explicit unresolved state before integration.

## Intersection audit of the baseline

The legacy names beginning with `Exact` describe a node family, not a
certification of its result.

| Route | Implementation observed at baseline | Numerical classification |
|---|---|---|
| `kernel_bridge::curve_curve` (lines 1632–1696) | dense piece samples, segment candidates, finite-difference Gauss–Newton and residual acceptance | numerical candidate refinement; no completeness proof |
| `kernel_bridge::curve_brep` (around 1731–1765) | dense curve segments intersected with display triangles | mesh approximation, not curve/surface residual certification |
| `kernel_bridge::brep_brep` (around 1839–1851) | closed-solid Boolean first; silently switches to mesh on a non-cancellation error, and for open sheets | mixed strategy, output method not exposed |
| `kernel_ops::exact_intersection` and `meet_curves` (lines 49–103) | intersection history, sampled edges, alternating projection where available, cubic NURBS fitting | source geometry-informed numerical approximation, not an exact locus or proof of completeness |
| `CurveGeometry::closest_parameter` | existing numerical search | no demonstrated global certification |

The next integration should expose an explicit result method and separate
a certified empty result from an unresolved search. Do not treat an
empty mesh result as proof that no intersection exists. Use exact
representations for evaluation, trimmed parameter domains for acceptance,
and conservative enclosures for candidate rejection. A Boolean intersection
with no positive-volume result cannot alone rule out tangential contact.
