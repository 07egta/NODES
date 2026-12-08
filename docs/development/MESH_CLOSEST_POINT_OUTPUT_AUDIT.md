# Mesh Closest Point output audit

Baseline: `54b8034b38e25038460ccc14e0ae30952ddf6565`.

Public component reference: [Grasshopper Docs: Mesh Closest Point](https://grasshopperdocs.com/components/grasshoppermesh/meshClosestPoint.html).

| Grasshopper MeshCP | NODES node-local result | Notes |
| --- | --- | --- |
| Point | `MeshClosestHit.point` | Existing primary Point unchanged. |
| Index (Integer) | `face_index: usize` | Zero-based index into the input triangle array, not a persistent or original CAD face ID. |
| Parameter (Mesh Parameter) | `face_index` plus `barycentric: [f64; 3]` | Triangle-local reference; weights follow input face corner order. Not a native GH Mesh Parameter or quad mapping. |
| Not a GH MeshCP output | `distance: f64` | Unsigned Euclidean distance in input coordinate units; NODES extension. |

The NODES input order remains Mesh, Point (GH documents Point, Mesh).
`mesh_fabrication::run_mesh_closest_item` is the typed node-local entry point;
`closest_point_with_reference` and the existing point-only
`closest_point` share the same candidate selection. The scan, projection,
edge fallback, strict less-than comparison, mesh validation, size limits and
cancellation cadence are unchanged. Exact distance ties retain the first
triangle in storage order, including shared edges/vertices. No epsilon tie
or second nearest search is introduced. Barycentric weights are derived
from the selected triangle and point via oriented area ratios.
Floating-point accuracy on highly ill-conditioned but accepted triangles
remains limited by the existing projection and arithmetic; no new robustness
or exact GH-runtime parity is claimed.

Empty, malformed, non-finite or degenerate meshes fail atomically using
the existing validation (cross-product norm below 1e-12 is rejected).
No sentinel face index, fake origin, or partial grouped result is published.
Invalid query input and cancellation likewise return errors.

## Scope and integration

No edits to BVH, spatial indexes, mesh storage, graph evaluator, persistence,
or UI. At this baseline `multi_port::declared_outputs` only lowers point XYZ
and Dispatch secondary endpoints. This patch therefore exposes the grouped
typed result for future graph integration; it does NOT advertise unroutable
ports or coerce the mesh parameter into a Point. The existing MeshClosest
node still publishes its original single Point through `run_item`.
Native Mesh Parameter, separate Integer data type, actual wire routing and
GH runtime oracle are not implemented here. Related grouped-output work
is tracked by #1119; this patch changes no files in that draft's scoped
standard-output module.

## Analytic regression fixtures

`tests/mesh_closest_point_reference.rs` checks analytic point, index, weights
and unsigned distance together, with absolute tolerance 1e-12 for these
small-coordinate examples. Independent expectations cover face interior,
two edges, vertex, zero distance, nonzero face index, reversed winding,
shared-edge tie with reversed face order, empty meshes, collinear/repeated
corners (including a mixed valid/invalid mesh), invalid index, invalid
query/type and cancellation. It reconstructs the closest point from the
reported triangle and weights and compares the legacy primary point API
and node result. These are mathematical fixtures, not captured GH output.

Run on the exact PR head:

```sh
cargo fmt --all -- --check
cargo test --locked --test mesh_closest_point_reference
cargo clippy --workspace --all-targets --locked -- -D warnings
```

Use the repository's existing PR Check workflow; do not substitute an
older SHA's check result. Keep this PR draft pending CI and integration review.
