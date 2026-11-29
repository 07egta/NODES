# Ω054 — 2D cell clipping robustness

Base at start: `c5692ebdcc1f103685b76e97345651e6630872b2`. Independent of the existing `omega054/bounded-voronoi3d` branch (no dedicated PR located at inspection). Preserve node IDs, ports, output ordering, site merge policy and dependencies. PR #193 already merged certified planar orientation/incircle predicates; #48 already integrated SolidCraft. Issue #169 covers GPU/CPU 3D partition paths. This change does not implement or claim those paths.

## Reproduced defect

A centered 100000 × 0.01 mm rectangle and sites (-0.001,0), (0,0), (0.001,0) should yield three cells. Central area = 0.00001 mm²; total = 1000 mm². Current normalized-coordinate cleanup deletes true corners whenever absolute cross product < 1e-14, collapsing the central cell to two vertices. A separate JavaScript arithmetic reproduction confirmed this; Rust execution is not yet available.

## Plan

- Remove only coincident consecutive vertices and certified collinear intermediate vertices, not small positive-area corners. Avoid endpoint interpolation when an endpoint is already on the clipping line.
- Use a local-origin area computation to reduce cancellation. Preserve existing area cutoff and site merge policy initially; apply shared cleanup to ordinary and weighted cells and Lloyd relaxation.
- Add thin cell, exact boundary, duplicate, area and weighted zero-weight parity regressions in existing test modules. No new dependencies or shared schema changes.

## References and scope

- GH1 community-maintained interface: https://grasshopperdocs.com/components/grasshoppermesh/voronoi.html (optional radius, boundary and plane, whereas current NODES is centered XY rectangle).
- GH2 official index: https://www.rhino3d.com/docs/grasshopper2/specs/ (separate version; no oracle comparison).
- Shewchuk, 1997, robust predicate motivation: https://www.cs.cmu.edu/~quake/robust.html (mathematics only; reuse NODES' existing exact orient2d, no external implementation copied).
- Houdini public interface: https://www.sidefx.com/docs/houdini/nodes/sop/voronoifracture (3D clipping and adjacency are later work, not claimed here).

## Implementation checkpoint

- `330f223c2328560109921e560d479ee73b7c0938`: ordinary Voronoi uses local-origin area, certified collinearity cleanup and endpoint-preserving clipping. Normalized area cutoff remains 1e-16; site merge threshold remains unchanged.
- `df926427f5042484bb7f1b4c207836724bc64de2`: reuse the same clipping in Power Diagram / Lloyd; add zero-weight parity and centroid regression.
- `2892801d81fc32ab6d2b3730a3b0e7fbfb132640`: Graph JSON roundtrip, evaluated ordinary/weighted parity, expected shared boundary coordinates and total area.

## Validation

This environment has no rustc/cargo on PATH and direct GitHub DNS fails; connector access works. Cargo gates and actual GUI remain unverified until CI/reviewer confirmation. AI generation: ChatGPT.

Independent arithmetic experiment (Python standard library, fixed seed 54; temporary reproduction, not compiled Rust): for 40 ordinary and 40 weighted partitions with 3–8 dyadic sites and dyadic weights in a normalized unit square, compute each expected area by exact Fraction half-plane clipping using squared-distance differences. The exact totals equal 1. Compare floating midpoint/bisector clipping with near-endpoint interpolation and translated triangle areas. Max individual area error, max total error and max power inequality violation were each 1.1102230246251565e-16. Thin fixture: 4/4/4 vertices; areas 499.99999499999996, 0.000010000000025123796, 499.99999499999996 mm²; total 1000 mm². Python float reproduction wall time at 16/64/128/256 sites: 0.000569/0.010646/0.042182/0.145109 seconds, total area residual 0 in these four runs. These are illustrative Python timings, not NODES benchmarks or a certified bound. The reproduction did not execute Rust cleanup/predicates; the unit and integration tests in the PR are still required.

## Remaining work / handoff

- Run all CONTRIBUTING gates using the workflow toolchain (Rust 1.100.0); inspect exact head SHA CI and GUI. At the source checkpoint, the workflow query returned no run; success is not established.
- Exact planar predicates classify represented vertices, not exact intersection coordinates; clipping still uses binary64. Investigate small edge artifacts, permutation sensitivity and exact-predicate power classifications separately. Do not remove existing tiny-area guard without testing downstream curve/export behavior.
- 3D box/convex-domain cells, tetrahedral Delaunay, 3D convex hull, sphere/nonconvex clipping, explicit adjacency graph, performance in Rust and GH1/GH2 versioned oracle remain open. Coordinate with the existing 3D branch and issue #169 before implementation.
- Draft PR #232, no direct main push, no merge, no dependency or serialization changes.
