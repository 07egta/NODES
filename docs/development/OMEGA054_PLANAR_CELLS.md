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
- Houdini public 22.0 interface: https://www.sidefx.com/docs/houdini/nodes/sop/voronoifracture (3D clipping and adjacency are later work, not claimed here).

## Validation

This environment has no rustc/cargo on PATH and direct GitHub DNS fails; connector access works. Cargo gates and actual GUI remain unverified until CI/reviewer confirmation. AI generation: ChatGPT.
