# Curve and boundary compatibility — 2026-12-07
Base: db4e2d07ffa13e790e50d19e52a29ba082d2fdcd.

Refs #405, #690, #692, #662. Review status: all four issues open.
- #886 implements curve tangent/frame/torsion modes and surface refinements; #1001 surface projection/analysis; #989 UV directions; #1020 native UV evaluation; #950 intersection component adapters. Do not reimplement those changes.
- #612 improves existing two-curve tween endpoint identity. New multi-section node will delegate its two-section path to the existing CurveTween adapter.
- #988/#993 edit existing curve operations; #1070 covers multi-sided patch. Avoid modifying their algorithms.
- #948 adds registry ID lock; new IDs must be appended and its lock regenerated after integration if needed.
- Public reference: https://www.rhino3d.com/docs/grasshopper2/specs/
- Public two-curve semantics: https://grasshopperdocs.com/components/grasshoppercurve/tweenCurve.html
- Boundary Surfaces is planar: https://grasshopperdocs.com/components/grasshoppersurface/boundarySurfaces.html
- GH curve Project onto Brep is different from the arbitrary-plane projection requested by #690: https://grasshopperdocs.com/components/grasshoppercurve/project.html

Planned scope: independent adapter module, append-only node IDs and access metadata, independent analytic tests. No common geometry kernel, evaluator, or multi-output model changes. Local checkout and cargo unavailable; draft until actual CI and GH comparison.
