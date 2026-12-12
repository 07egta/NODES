# Curve intersection output contract audit

Base: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`. Scope: CCX, CLX, PCX node contracts and independent analytic fixtures, not an intersection solver.

## Public component ports (ordered)

| Component | Outputs |
| --- | --- |
| Curve / Curve | P: Point, tA: Number, tB: Number |
| Curve / Line | P: Point, t: Number, N: Integer |
| Curve / Plane | P: Point, t: Number, uv: Point |

Sources: [McNeel CCX](https://www.rhino3d.com/docs/grasshopper/Intersect/Curve-Curve/), [CLX](https://grasshopperdocs.com/components/grasshopperintersect/curveLine.html), [PCX](https://grasshopperdocs.com/components/grasshopperintersect/curvePlane.html), [RhinoCommon IntersectionEvent](https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.intersect.intersectionevent/), [RhinoCommon CurveLine](https://developer.rhino3d.com/api/rhinocommon/rhino.geometry.intersect.intersection/curveline).

RhinoCommon events distinguish points and overlaps and carry parameter intervals. That is not a separate overlap output on these GH components. GH flattening of overlaps, order of multiple events, and component-specific infinite-line behavior still need a versioned GH runtime capture. The fixture records analytic geometry, not a capture or a claim of exact GH ordering.

## Actual main behavior and blockers

- `ExactCurveCurve` uses `kernel_bridge::curve_curve`, returning only `Vec<P3>`. The solver has local piece parameters during refinement but discards them and deduplicates by position. Repeated visits to the same position cannot be recovered by an adapter. A closest-point lookup is not a lossless inverse; do not substitute it for event provenance.
- No dedicated Curve/Line intersection NodeKind is registered. `CurveLine` constructs a line; `CurveLineLine` is finite segment/segment and is not CLX. Treat CLX as absent, not implemented.
- `CurvePlaneIntersect` uses an axis and a position, not a general plane frame. Its sampled point/segment records lack native curve parameter provenance and plane UV. `CurveLinePlane` is finite straight segment/plane and is not PCX.
- `multi_port::declared_outputs` exposes Result and generic XYZ projections for point results. These are not tA/tB/t/uv. The graph/evaluator migration (#1042/#1043) and #1033 catalog work are separate. Native Value/DataType also currently lacks a distinct integer and plane value type.
- #843 owns curve/curve refinement and a proposed curve-plane event API, #535 owns the legacy plane contact behavior, #841 owns finite line intersection math. No kernel, shared evaluator, port registry, persistence or acceleration changes in this increment. Coordinate event provenance with those owners rather than duplicate their algorithms.

## Independent fixtures

`tests/fixtures/curve_intersection_contract.json` records exact straight-line crossings, reversed operand, multiple hits, endpoint, disjoint, sampled vertex contacts, shifted native domains, quadratic tangency, reversed partial overlap, CLX infinite-line and no-hit, rotated plane UV and coplanar overlap. Parameters are hand-derived (e.g. a crossing at 1/4 of domain [2,6] is 3); for reversed overlap the endpoints are paired in A's direction. Do not interpret an oriented pair as the sorted Rhino interval.

`cargo test --locked --test curve_intersection_contract` runs eight active point cases through the actual existing node entry points plus malformed-input/cancellation checks. The two known sampled plane contact cases are opt-in via `cargo test --locked --test curve_intersection_contract -- --ignored` until #535 is integrated. The JSON native-event cases and named port definitions are future integration expectations, not tests of current native output. They must be connected to the eventual event-bearing API, independently checking matching branch paths, corresponding event counts, typed ports, parameter domains, UV frame, no-hit behavior and repeated visits. Do not turn pending expectations into passing assertions against only the fixture itself.

## CI

Existing Check workflow already runs fmt, check, strict Clippy and all-target tests on Linux/Windows. The develop branch push triggers Check on its own head; PR checks may instead build a merge ref. Report the exact head SHA and results separately; do not infer success from older runs or from fixture authorship.
