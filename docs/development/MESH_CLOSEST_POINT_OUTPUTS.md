# Mesh Closest Point: node-local output contract

Base: `54b8034b38e25038460ccc14e0ae30952ddf6565`. Scope: existing MeshClosest implementation and independent analytic fixture only.

## Public reference and compatibility

- [Grasshopper Mesh Closest Point](https://grasshopperdocs.com/components/grasshoppermesh/meshClosestPoint.html): inputs Point, Mesh; outputs Point, face Index, Mesh Parameter. Distance is **not** a GH1 standard output.
- [RhinoCommon MeshPoint](https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.meshpoint/): the reference includes face-local barycentric coordinates, mesh identity, and triangle/quad semantics.

NODES keeps its saved input order (Mesh, Point) and existing single Point output unchanged. The new node-local `run_closest_outputs` returns one `MeshClosestHit`: point, original zero-based triangle-array face index, unsigned Euclidean distance in model units (NODES extension), and optional triangle-local barycentric coordinates in stored vertex order. All refer to a single winning candidate. Barycentric weights are computed after selection, not by another search; the range check allows round-off of 1e-9 in weights and returns None otherwise. The local triangle coordinates are not a native GH Mesh Parameter or a quad/mesh-identity representation.

The strict existing squared-distance comparison retains the first triangle on exact ties, including shared edges/vertices; this is a NODES deterministic choice, not a claim about Rhino tie ordering. Existing validation rejects an empty/no-face mesh, degenerate or invalid triangle references, invalid query, and cancellation. It does not skip invalid faces or publish a partial result. No change to spatial search, BVH, mesh storage, validation policy, or other geometry algorithms.

## Verification

Run `cargo test --locked --test mesh_closest_point_outputs`. The fixture asserts independent analytic point/index/distance/weights (absolute tolerance 1e-12), reconstructs the point on its referenced triangle, compares the legacy API and node output, and covers interior, edge, vertex, on-surface, exact ties, empty mesh, degenerate triangles, invalid index/query and cancellation.

The existing Check workflow runs fmt, check, Clippy and all-target tests. Local Rust and a Rhino/Grasshopper runtime were not available during authoring; CI status must be recorded for the actual head SHA. This is not complete Grasshopper parity.

Current main only lowers XYZ and Dispatch secondary ports. This change intentionally does not advertise unrouteable secondary ports or modify graph/evaluator/UI/persistence; native port registration and native Mesh Parameter remain follow-up integration work (see #1119 and the native multi-port migration).
