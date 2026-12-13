# B-rep / Plane: independent C/P output audit

Baseline: [main `54b8034b`](https://github.com/07egta/NODES/commit/54b8034b38e25038460ccc14e0ae30952ddf6565).
Scope: independent output fixtures only; no intersection kernel, Boolean, trim, sew,
shared value type, graph evaluator, mesh intersection or node registration changes.

## Public output contract

[Grasshopper 1 official documentation](https://www.rhino3d.com/docs/grasshopper/Intersect/Brep-Plane/)
defines Brep (B) and Plane (P) inputs and two distinct output channels: section
curves (C, Curve) and section points (P, Point). The plane is infinite.
[RhinoCommon BrepPlane](https://mcneel.github.io/rhinocommon-api-docs/api/RhinoCommon/html/M_Rhino_Geometry_Intersect_Intersection_BrepPlane_1.htm)
also returns curves and points separately. Its success boolean is not a third
Grasshopper output. The API permits joining curves; do not infer undocumented
GH item order, seam, joining, tolerances or face-overlap behavior from the signature.

## Current implementation gap

- `src/model.rs` on this baseline registers CurvePlaneIntersect and
  MeshPlaneSection, but no native BrepPlane node.
- `src/gh_params_mesh.rs` exposes MeshPlaneSection as a curve-only mesh
  approximation; it is not a B-rep/plane event producer.
- `crates/sc-geom/src/section.rs` provides SectionGeometry with plane-local
  curves, oriented wires, regions, and isolated contacts. It validates structural
  consistency and converts closed wires to Loop2; it does not compute a B-rep cut.
- `src/kernel_ops.rs::exact_intersection` intersects two BrepValue objects,
  returning curves only. This is not a substitute for a B-rep/plane event API.
- [Open Draft #950](https://github.com/07egta/NODES/pull/950) introduces
  BrepPlaneSectionApprox from the existing preview mesh, with a single Curve
  output and explicit unsupported contacts. It has its own tests and source
  modifications; this PR does not duplicate or depend on that implementation.
  Its head `556f364928b3747a6f3f416aae9837ca788e3291` had a failing Check
  workflow (formatting), not a verified native C/P adapter.

A faithful native C/P node and a B-rep producer for these two event channels are
not present in the audited baseline. Implementing the missing producer or
changing the preview node would cross this audit's boundary. No real node-level
parity claim is made.

## Independent fixture contract

`tests/fixtures/brep_plane_output_contract.json` contains analytic box bounds,
a hand-constructed producer-shaped SectionGeometry payload and independently
specified world-space C/P expectations. Coordinates are in millimetres.
The exact fixture tolerance is 1e-8 mm; this is not a GH tolerance claim.

| Case | C (connected fixture paths) | P (isolated contacts) |
| --- | --- | --- |
| Translated and rotated plane through box | 1 closed rectangle | 0 |
| Plane touches only a box vertex | 0 | 1 |
| Plane touches a box edge | 1 open segment | 0 |
| Plane misses box | 0 | 0 |
| Plane through two disconnected boxes | 2 separate closed rectangles | 0 |
| Plane through one box and touching another | 1 closed triangle | 1 |

These are mathematical expectations for the chosen fixtures, not measured
Rhino/Grasshopper outputs. They intentionally avoid face-coincident overlap.
Some payload segment directions are reversed to exercise oriented wire uses.
Output C must preserve each path's connectivity/closed status; P must contain
isolated contacts in world space, not curve vertices or invented degenerate
curves. A successful empty result differs from a malformed result.
The test-only line projection uses the existing SectionGeometry API, including
to_loop for closed wires, and independently checks literal world coordinates
against the twelve edges of each input box. It is not production conversion,
and does not establish a policy for joining non-linear curves.

## Verification

```sh
cargo test --locked --test brep_plane_output_contract
```

The existing Check pull_request workflow includes cargo test --all-targets
--locked, so the new integration test is discovered without modifying shared CI.
The ordinary pull_request checkout tests GitHub's synthetic merge SHA; the
workflow run is associated with the PR head and the two SHAs must not be confused.

The fixture's analytic coordinate mapping and box-edge witness sets were
independently checked before submission. Rust compilation and actual GH runtime
tests were not run locally (no cargo / GitHub DNS in the available container).
Draft until CI and the missing node/producer are resolved.

When a native producer and C/P adapter exist, reuse these fixtures in an
end-to-end node test: construct the input B-rep(s), invoke the existing native
API, then the registered node, compare the two channels independently using
geometric matching rather than relying on curve order/seams, and assert that
empty success is not conflated with failure. Do not silently substitute preview
mesh intersections or represent point contacts as zero-length curves.
