# GRASSHOPPER EXPANSION Ω05 — indexed mesh incidence

Base: `b7cce51949ef229eb655bd004d87ee9880d739ac`. Scope deliberately avoids duplicating concurrent PRs.

## Added nodes
- MeshVertexNeighbours, MeshVertexFacets, MeshEdgeFacets: GH2 topology concepts, independent indexed triangle implementation.
- MeshFacetNeighbours: NODES extension (shared-edge face adjacency).
- All return zero-based original index lists in ascending order. Coincident positions with distinct indices are not welded. Non-manifold edges return every incident face. Facet queries do not count a vertex-only contact.
- Ordinary item matching; when several query items share a branch, their output lists concatenate under the existing evaluator contract. Graft query inputs when separate branches are needed. GH2's port and Data Tree semantics are not certified.
- One linear triangle scan per query (plus input validation), with ordered deduplication only for vertex neighbours; bounded result and cooperative cancellation. No permanent half-edge or CSR structure is claimed. Many repeated queries are not accelerated yet.
- These topology outputs do not certify closedness, orientation, self-intersection, material containment or printability. Existing MeshAudit and MeshSelfContact remain separate, limited diagnostics.

## Coverage and overlap
- Existing main: MeshEdges, MeshBoundary, MeshNormals, MeshClosest, exact weld, whole-face unweld, local normal unification, smoothing, Catmull–Clark approximation, nonmanifold edge diagnostics; Merge already concatenates mesh branches (no Boolean union or weld).
- PR #99: boundary loops, disjoint components, Euler statistics, hole-fill safety.
- PR #215: vertex normals, ray hits, plane section, decimation and other GH mesh nodes.
- PR #224: BVH, exact contact, restricted plane split/Boolean.
- PR #221: SubD crease behavior and conversion safety.
- Remaining: Mesh Shadow projection union, true quad remesh (current Mesh stores triangles), tolerance/angle weld, full half-edge editing, adjacency cache, exact general self-intersection and shell containment. Do not label as GH verified.

## Public reference
- GH1 Mesh component list: https://grasshopperdocs.com/addons/grasshopper-mesh.html
- GH2 official component index: https://www.rhino3d.com/docs/grasshopper2/specs/
- GH2 Quad Remesh: https://www.rhino3d.com/docs/grasshopper2/specs/00000000e7a74dd7b7cb5d67bfc2a2a0.html

## Verification
Six Rust regression tests added (vertex incidence, edge/facet incidence, non-manifold and isolated vertices, invalid inputs/cancel, output budget, catalog registration).
```sh
cargo fmt --all --check
cargo test --locked --lib mesh_topology_queries
cargo check --locked --all-targets
```
Local cargo/rustc/rustfmt unavailable; direct git DNS fails. Tests and performance not executed; CI and GH1/GH2 oracle comparison pending. Keep draft until required gates pass.
