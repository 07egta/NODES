# Structured mesh generation

## Scope

- Existing Sphere, Plane, Box, Cylinder and three-index MeshConstruct nodes remain compatible. Sphere generation now preallocates and reuses azimuth trigonometry; invalid direct counts are rejected.
- New structured plane with independent U/V face counts, subdivided welded box, segmented cylinder with optional caps, ordered point-grid mesh and explicit quad-index constructor.
- Mesh uses the existing indexed triangle representation. Quad boundaries are represented by two triangles; native quadrilateral face metadata, optional vertex colours, arbitrary point-cloud triangulation, GH2 multi-row/path grouping, and GHX component mapping are not implemented.
- Coordinates are in the existing primitive coordinate conventions (XY plane, box/cylinder bottom Z=0); arbitrary placement can use existing Transform nodes.
- Grid U/V count points, not cells. Each branch supplies exactly U*V points in U-fastest order. A closed direction requires at least three distinct samples, without a repeated seam endpoint. Grid normals follow the supplied point order; no global normal repair.
- Quad input uses explicit groups of four indices, not mixed arities. Diagonal AC is preferred; BD is chosen if it yields consistent normals instead. Degenerate triangles fail existing validation. No claim of general nonplanar polygon validity.
- Box shares edge indices by integer lattice coordinates. This is deliberately welded, unlike Grasshopper 1's unwelded box primitive.
- Existing mesh coordinate, vertex, triangle and graph-weight limits apply. No changes to NURBS tessellation, remeshing, repair, analytics or rendering.

## Verification

`cargo test --lib mesh_generation`

`cargo test --lib sphere_generation_preserves_closed_poles_and_rejects_invalid_counts`

`cargo test --release --lib structured_mesh_generation_benchmark -- --ignored --nocapture`

The manual benchmark records seven timed runs after warm-up, including mesh validation. It has no flaky timing threshold. Performance improvement is not claimed without measured results.

## Public references

- https://grasshopperdocs.com/components/grasshoppermesh/constructMesh.html
- https://grasshopperdocs.com/components/grasshoppermesh/meshPlane.html
- https://grasshopperdocs.com/components/grasshoppermesh/meshSphere.html
- https://grasshopperdocs.com/components/meshedit/meshFromPoints.html
- https://www.rhino3d.com/docs/grasshopper2/specs/0000000071b04ccfbc4aa5108314745c.html
