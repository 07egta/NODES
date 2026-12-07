# #1046 — Standard component multi-output audit (partial)

Base: `b6adb9e7688104acc1971ac87c617ca8b9fc0699`. Reuse #312 (merged XYZ endpoint lowering), #867 (merged named Dispatch modifiers and adapter allocation), #855/#876 (merged Dispatch persistence and disabled sink regression), #873 (merged experimental inspector), #746 (open experimental editor). #1042–#1045 own graph, evaluation, UI and persistence respectively.

The actual main graph declares port 0 (legacy Result), XYZ (IDs 1–3) for Point-valued components, and Dispatch A/B (IDs 1–2). Its lowering explicitly accepts only coordinate projections and Dispatch. Do not add new entries to that registry until routing can evaluate them. This increment supplies a node-local grouping API `standard_outputs::solve` over the existing `PortId`, `OutputPort`, `Tree`, matching and geometry APIs. It accepts transformed input trees excluding legacy selectors, computes all supported outputs in component order, and never edits the graph, evaluator, serializer or UI. No dependency changes.

| GH1 component | GH1 output order / type | Existing NODES implementation | Grouped API | Remaining |
|---|---|---|---|---|
| Deconstruct Point | X,Y,Z: Number | PointComponent axis selector, #312 producer projections | X,Y,Z | graph integration |
| Deconstruct Vector | X,Y,Z: Number | VectorComponent selector, point tuple | X,Y,Z | distinct Vector type |
| Dispatch | A,B: generic lists | SetDispatch side selector; named ports via #867 | A,B, one partition | engine integration, legacy paths unchanged |
| Split List | A,B: generic lists | SetSplitHead/Tail | A,B, one split | GH index edge cases and list matching capture |
| Split Tree | Positive,Negative: trees | SplitTree mask + side | both, one path classification | multi-mask/full GH grammar |
| Tree Statistics | Paths: Path list; Length: Integer list; Count: Integer | per-path numeric counts | Length,Count (ID 1 reserved) | Path and Integer types, GH output path oracle |
| Deconstruct Plane | Origin: Point; X,Y,Z axes: Vector | PlaneDeconstruct part selector | all four from one frame | native Plane/Vector types |
| End Points | Start,End: Point | CurveStart/End | both | graph integration |
| Evaluate Curve | Point, Tangent, Angle | CurveEvaluate + CurveTangent | Point,Tangent | one-sided kink angle, GH native domain |
| Evaluate Length | Point,Tangent,Parameter | CurveEvaluateLength | all three; shared length inversion | normalized length toggle, native parameter conversion |
| Evaluate Surface | Point,Normal,U,V,Frame | EvaluateSurface + SurfaceDirection | first four from one sample | Plane frame, GH unit/scale capture, native UV |
| Principal curvatures | principal curvature values (component version dependent) | SurfacePrincipalCurvatures returns two sorted values | minimum,maximum | component identity, principal directions and oracle |
| Deconstruct Mesh | V: Point; F: Mesh Face; C: Colour; N: Vector | MeshVertices/MeshFaces/MeshVertexNormals | not added | native face/colour, mesh attribute support; no fake tuple |
| Bounding Box | world/orientation boxes: Box | DisplayBoundingBox produces axis-aligned wireframe | not added | native Box, plane orientation and exact bounds |
| Deconstruct Box | Plane, X/Y/Z: Domain | no native Box | not added | Box/Plane/Domain types |
| Curve Closest Point | point, parameter, distance | separate CurveClosestPoint/Parameter | not added | shared closest solve, GH parameter |
| Area / Volume | scalar, centroid | MeshArea/MeshVolume, CurveArea/Centroid, ExactArea/Volume | not added | shared mass properties, distinguish approximations |
| Divide Curve / Surface | points, tangents/normals, parameters | existing divide nodes | not added | list/tree access and output grouping |
| Deconstruct Brep | faces, edges, vertices | existing B-rep topology helpers | not added | native trim/topology and ordering |
| Curve/Curve, Curve/Plane intersection | point(s), parameters, overlaps depending component | legacy adapters and independent intersection PRs | not added | coordinate with intersection owners |
| Sort List | keys, sorted values | SetSortByKeys | not added | stable pair ordering, coordinate list PR |
| Mesh Split Plane | Above, Below: Mesh | MeshSplitPlane | not added | shared split kernel, coordinate geometry owner |

## Semantics and limits

- IDs 1–3 remain reserved on existing Point-output nodes; added node-local descriptors there start at 4. Legacy Result always remains port 0, never overwritten. Dispatch IDs are exactly the existing IDs. New IDs are proposals for integration, not serialized endpoints.
- NODES represents vectors as Point and integer quantities as Number; no native Path, Plane, Face, Colour or Box output is fabricated. NODES uses normalized curve/UV parameters. Evaluate Length returns normalized parameter, with an absolute length input.
- Existing ordinal branch matching and item matching modes are reused; sparse/empty matched branches are retained. Split Tree assigns each original branch to one result; GH1 mask subset unchanged. Tree Statistics uses a root list of lengths in sorted path order and a root scalar count including empty branches; legacy per-path counts unchanged.
- Atomic node-local error/cancellation (no partial output); future evaluator integration can decide independent port errors. A singular tangent/normal fails the group rather than supplying bogus values. List index is required to be a bounded nonnegative integer (new API); old selector routes remain unchanged. No claims of identical Grasshopper path shapes in complex matching scenarios.
- Tests contain independent numeric and topology expectations plus legacy comparisons. No actual GH run, no local Rust toolchain/checkout available in this chat environment. CI required. This is a partial draft and must not close #1046.

## Public reference

GH1 third-party component inventory (public descriptions, not executable oracle): [Point](https://grasshopperdocs.com/components/grasshoppervector/deconstruct.html), [Vector](https://grasshopperdocs.com/components/grasshoppervector/deconstructVector.html), [Plane](https://grasshopperdocs.com/components/grasshoppervector/deconstructPlane.html), [Dispatch](https://grasshopperdocs.com/components/grasshoppersets/dispatch.html), [Split List](https://grasshopperdocs.com/components/grasshoppersets/splitList.html), [Split Tree](https://grasshopperdocs.com/components/grasshoppersets/splitTree.html), [Tree Statistics](https://grasshopperdocs.com/components/grasshoppersets/treeStatistics.html), [End Points](https://grasshopperdocs.com/components/grasshoppercurve/endPoints.html), [Evaluate Curve](https://grasshopperdocs.com/components/grasshoppercurve/evaluateCurve.html), [Evaluate Length](https://grasshopperdocs.com/components/grasshoppercurve/evaluateLength.html), [Evaluate Surface](https://grasshopperdocs.com/components/grasshoppersurface/evaluateSurface.html), [Deconstruct Mesh](https://grasshopperdocs.com/components/grasshoppermesh/deconstructMesh.html), [Bounding Box](https://grasshopperdocs.com/components/grasshoppersurface/boundingBox.html). [Official GH2 inventory](https://www.rhino3d.com/docs/grasshopper2/specs/) is a separate version, not a GH1 parity oracle.
