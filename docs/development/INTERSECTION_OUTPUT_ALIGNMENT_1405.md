# Issue #1405 — intersection output alignment / GH1 vs GH2

Baseline: [29305e2b9b9015ac1143966cab004438eed03623](https://github.com/07egta/NODES/commit/29305e2b9b9015ac1143966cab004438eed03623). Audited 2026-12-08. Partial, do not close #1405.

## Non-overlap and evidence

- [#1239](https://github.com/07egta/NODES/pull/1239), head a365f63987c80b13c9f931532863605f2f206b61, Check [47939194377](https://github.com/07egta/NODES/actions/runs/47939194377) successful (Linux and Windows): CCX, CLX, PCX analytic fixtures and descriptions.
- [#950](https://github.com/07egta/NODES/pull/950), head 556f364928b3747a6f3f416aae9837ca788e3291, Check [47715495257](https://github.com/07egta/NODES/actions/runs/47715495257) failed at formatting, Windows skipped: CCX, PCX, Mesh-Ray first/hit companions, approximate Brep section. These separately evaluated companions are not one grouped result.
- [#843](https://github.com/07egta/NODES/pull/843), head 4b5cb5c808bb2d687990a3482a04e627290b2342, Check [47534567801](https://github.com/07egta/NODES/actions/runs/47534567801) failed: native curve refinement and proposed plane contacts.
- [#535](https://github.com/07egta/NODES/pull/535), head f543a8bef25f2163fd7d80b176062792d4cc3ef3, Check [46769312765](https://github.com/07egta/NODES/actions/runs/46769312765) successful: sampled curve-plane contacts.
- [#1119](https://github.com/07egta/NODES/pull/1119), head 293c4e4f34177474384d64fab5f36b9f730dd38c, Check [47938938045](https://github.com/07egta/NODES/actions/runs/47938938045) failed: node-local grouped standard components.
- Changed filenames were reviewed for all five; this increment avoids their source files, registries, existing test files and kernels. No dependency on their unmerged branches. No change to port IDs, evaluator, document formats, or CI workflows.

## Public contracts are version-specific

GH1 columns use the community-hosted component descriptions linked below; they do not identify a captured runtime build. GH2 columns are from McNeel's official generated component pages. Identifiers are pin names, not proposed NODES PortIds. A dash means no corresponding GH component is established here, not an exhaustive absence claim.

| Operation | GH1 pins in order | GH2 pins in order | NODES main |
| --- | --- | --- | --- |
| [CCX](https://grasshopperdocs.com/components/grasshopperintersect/curveCurve.html) | P, tA, tB | [Nx, Pt, L1, L2](https://www.rhino3d.com/docs/grasshopper2/specs/000000009380495285d22895b72008ff.html) | ExactCurveCurve: points only; world-position dedup loses event identity |
| [CLX](https://grasshopperdocs.com/components/grasshopperintersect/curveLine.html) | P, t, N | [Pt, Lc, Lp, Ty](https://www.rhino3d.com/docs/grasshopper2/specs/00000000525a40fbbbc28fe0723b4ca2.html), 9.3.26341.6001 | No dedicated infinite-line adapter; finite line-line is different |
| [PCX](https://grasshopperdocs.com/components/grasshopperintersect/curvePlane.html) | P, t, uv | [Pt, Lc, Uv](https://www.rhino3d.com/docs/grasshopper2/specs/00000000dd7f42f8980262a60efe4259.html), 9.3.26331.6001 | CurvePlaneIntersect: sampled axis-plane points |
| [SCX](https://grasshopperdocs.com/components/grasshopperintersect/surfaceCurve.html) | C, P, uv, N, t, T | [Nx, Pt, Ov, Lc, Ls](https://www.rhino3d.com/docs/grasshopper2/specs/000000002f2e46e1af6e6d791994b596.html) | ExactCurveBrep expects Brep, not mathematical Surface; points only |
| Surface-Surface | — | [Nx, Cs](https://www.rhino3d.com/docs/grasshopper2/specs/00000000c339491f916b9e4ba02bf584.html), 9.3.26338.22001 | ExactBrepBrep accepts Brep, not native Surface |
| [BCX](https://grasshopperdocs.com/components/grasshopperintersect/brepCurve.html) | C, P | — | ExactCurveBrep: points only, no overlap curves or parameter identity |
| [BBX](https://grasshopperdocs.com/components/grasshopperintersect/brepBrep.html) | C, P | — | ExactBrepBrep: curves only, no isolated point events; solid checked numerical path and open-sheet mesh approximation |
| [Brep-Plane](https://grasshopperdocs.com/components/grasshopperintersect/brepPlane.html) | C, P | [Surface Section: Cr](https://www.rhino3d.com/docs/grasshopper2/specs/00000000845c4944941bb539f5a01807.html), 9.3.26338.22001 (Surface input, not identical contract) | No established independent typed section outputs here |
| [Mesh-Ray](https://grasshopperdocs.com/components/grasshopperintersect/meshRay.html) | X, H | [Pt, Rt](https://www.rhino3d.com/docs/grasshopper2/specs/00000000e2a34c51bb9fdeff5a9c76c2.html), 9.3.26338.22001 | MeshRayHits: all forward points, ordered by distance |
| [Mesh-Curve](https://grasshopperdocs.com/components/grasshopperintersect/meshCurve.html) | X, F | [Pt, Fi](https://www.rhino3d.com/docs/grasshopper2/specs/0000000079704be18af5141bed3084ec.html) | Face-index provenance not exposed by a dedicated adapter in the audited registry |
| [Mesh-Mesh](https://grasshopperdocs.com/components/grasshopperintersect/meshMesh.html) | X | [Nx, Pl, Ov](https://www.rhino3d.com/docs/grasshopper2/specs/00000000c6174be6bc1e5e9a0c910cfa.html), 9.3.26341.6001 | Do not substitute a solid mesh Boolean for intersection polylines/overlap regions |
| [Mesh-Plane](https://grasshopperdocs.com/components/grasshopperintersect/meshPlane.html) | C | [Mesh Section: Pl](https://www.rhino3d.com/docs/grasshopper2/specs/000000004bc544a0b6d634d803fbd1f9.html), 9.3.26338.22001 | MeshPlaneSection: legacy polyline curves with origin/normal inputs |

No GH2 build footer was visible in the retrieved CCX, SCX and Mesh-Curve pages; build unknown for those snapshots. The versions above are documentation exports, not runtime captures. GH2 loci are not just GH1 native scalar parameters. GH2 Mesh-Ray's Rt is not GH1's Boolean H, nor necessarily model-unit distance. GH2 CLX Ty enumerates trailing (0), interior (1), leading (2); these are not crossing/tangent/overlap classifications. GH2 Mesh-Mesh count excludes overlaps. Do not conflate NODES diagnostic lanes with any of these official pins.

RhinoCommon [IntersectionEvent](https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.intersect.intersectionevent/) provides point and overlap variants, including interval endpoints, independently of GH pin flattening. It does not establish GH output order, branch matching, overlap flattening, miss sentinel, or seam conventions. See also [CurveBrep](https://developer.rhino3d.com/api/RhinoCommon/html/M_Rhino_Geometry_Intersect_Intersection_CurveBrep.htm) for distinction between successful empty results and partial results on failure.

## Executable analytic coverage

Run:

    cargo test --locked --test intersection_output_alignment_1405

The new tests exercise existing node entry points, not a copy of the intersection algorithm:
- BCX: exact 2x2x2 box and line crossing opposite faces at (-1,.25,.75) and (1,.25,.75); separate XYZ connections to three Reroute nodes, tagged save/load, reordered output requests, reversed traversal and cache invalidation on a miss. Compare per-branch coordinate lanes item-by-item; XYZ is explicitly not t/UV.
- Open BBX: intersect bounded XY and YZ sheets, expect union of segments x=z=0, y in [-1,2], no gap, duplication or arbitrary orientation assumption. Swap operands, translate one support away, and cancel with valid inputs. This is open B-rep preview accuracy, not an SSX test on native mathematical surfaces.
- Mesh Ray: unordered layers at z = 5,-2,1,3. Verify traversal order and origin hit, reverse direction, magnitudes .25/1/100, reversed face order/winding, miss, zero direction and cancellation. This tests legacy all-hit, not GH first-hit output or ray parameter.
- Absolute coordinate/extent tolerance 1e-6 in fixture units; not a general tolerance certification. No changes to the shared intersection solvers.

## Pending independent expectations (not counted as passed tests)

| Case | Analytic oracle | Remaining adapter/evaluator work |
| --- | --- | --- |
| SCX shifted domains | S(u,v)=(2u+1,3v-2,0), u in [2,5], v in [-1,3]; C(t)=(7,1,t-4), t in [1,7]. One hit (7,1,0), t=4, uv=(3,1), N=(0,0,1), tangent=(0,0,1), zero overlap curves. Reverse C(t)=(7,1,4-t): same hit and parameter, opposite tangent. | Native Surface/Curve event record and GH1/GH2 locus conversion, matching all event-indexed lanes. |
| SCX mixed contact and overlap | Same S, polyline (7,1,-1)→(7,1,0)→(9,1,0)→(9,1,1). Nonzero overlap from (7,1,0) to (9,1,0); exact world length 2 and UV interval from (3,1) to (4,1). | Do not count overlap endpoints as independent point contacts without runtime evidence; classify first, project later. |
| CCX repeated visit | A(t)=(t,0,0), t in [-1,1]; B is piecewise linear through (0,-1,0),(0,1,0),(1,1,0),(1,-1,0),(0,-1,0),(0,1,0), knots 0..5. At (0,0,0) there are distinct B parameters .5 and 4.5; also at (1,0,0), B=2.5. | Current coordinate dedup destroys identity. Distinct events must retain both operand parameters, not reconstruct by closest point. |
| Periodic seam | Unit circle C(t)=(cos(t),sin(t),0), t in [0,2π], cut by x-axis. Distinct geometric hits (+1,0,0),(-1,0,0); t=0 and 2π represent seam aliases of the first. | Preserve original periodic-domain identity and distinguish seam aliases from unrelated retracing; exact GH flattening requires capture. |
| BBX isolated contact | Unit spheres with centres (0,0,0) and (2,0,0). Only (1,0,0); no positive-length intersection curve. | Empty curve list does not prove disjointness. Point lane unavailable. |
| Mesh-Curve face index | Three triangles at z=3,-1,1 in that input order; segment (0,0,0)→(0,0,4), through each triangle interior. Mathematical forward event pairs (0,0,1)→2 and (0,0,3)→0, no hit at face 1. | Return original face indices paired with points; if order is rearranged, move whole event tuples. Actual GH order unverified. |
| Mesh-Ray parameter | R(s)=(0,0,0)+s(0,0,4), layers z=1 and 3. First point (0,0,1), s=.25 on this explicitly parameterized mathematical line, distance=1. | GH2 line parameter convention and miss behavior must be captured; never assign GH2 Rt by assuming normalized direction length. |
| Mesh-Mesh overlap | Two identical triangles [(0,0,0),(2,0,0),(0,2,0)]. Overlap area=2, no transverse intersection. | GH2 overlap region lane distinct from intersection polylines and count. |

## Acceptance boundary

Keep a single event record per actual solver event (original operand identity, native parameters/intervals, event kind and residual). Project each component/version's lanes atomically from this result; do not independently sort or filter point, parameter and face-index lists. Unequal-cardinality overlap and point lanes are separate collections, not zipped together. Unsupported classification, cancellation, and invalid input are distinct from a proven empty result. Share a computation across requested output ports using the existing evaluator's future multi-output contract, not new ad hoc caching.

The main bridge returns Vec<P3> for CCX/BCX and Vec<Curve> for BBX; it discards provenance. The graph currently lowers generic XYZ and Dispatch ports, so registering additional port IDs without corresponding evaluator and event API would be misleading. Coordinate with #1042/#1043/#1046, #843 and #950. Do not alter those foundations here. Native GH1 and GH2 runtime, exact ordering, true parameter/overlap ports, shared one-evaluation guarantee for those ports and full #1405 closure remain unverified/unimplemented.

The local environment lacks cargo/rustc and direct Git transport; CI is the compilation/test mechanism. Check the exact Draft head SHA and jobs independently; do not treat older PR success, a queued job, or this document as a passing test.
