# Mesh attribute sidecar API

The graph's existing model::Mesh stores only vertex positions and triangle indices. The kernel display mesh is a separate representation; its normals are not authored graph attributes. This module adds a public Rust API without changing either geometry representation, graph value enum, topology editing, rendering, materials, or import/export.

## Semantics

- AttributedMesh shares an immutable Arc<Mesh> and one Arc<Vec<T>> per present column. Clone shares geometry and columns. Setters take ownership of vectors and validate them before replacement; clearing is explicit.
- Vertex normals (XYZ), face normals (XYZ), tangents (XYZ plus handedness +/-1), vertex UV (two finite coordinates), vertex linear RGBA ([0,1]), and up to 32 named finite face scalar columns. Each column must have exactly one element per vertex or triangle. Normals and tangent directions are normalized with scaling. Tangent orthogonality to a separate normal is not enforced; no texture seam splitting is performed.
- Missing columns are distinct from zero-valued or present empty columns. Individual access checks indices. Geometry with out-of-range triangle indices or non-finite coordinates is rejected. Degenerate triangles may carry authored attributes but cannot produce a derived face normal.
- Vertex interpolation uses explicit triangle indices and nonnegative barycentric weights summing to one (tolerance 1e-12). Normals and tangent directions are renormalized; zero directions and mixed handedness are errors. UV and linear RGBA are interpolated componentwise. UVs are not wrapped. Individual interpolation methods allow sampling one column without unrelated missing or invalid direction data affecting it.
- Triangle scalar/normal lookup is piecewise constant. face_scalar_to_vertices provides an explicit equal incident-triangle-weight average; isolated vertices are errors. It is not area-weighted.
- transfer accepts one explicit source correspondence per target vertex and triangle. It supports exact index remapping and barycentric vertex samples; face columns copy by face index. Source and target may have different topology; no geometry is edited or copied. The caller must construct nearest/projected correspondences using the appropriate spatial API; this module deliberately does not implement spatial search.
- Operations check cancellation, use contiguous columns, preallocate output with fallible reserve, and do not allocate per element. Transfer is linear in correspondence lengths times present column counts, excluding caller-side correspondence search. Memory is proportional to target columns; the 32-column cap is not a full process-memory budget.

## Validation

Small regression tests cover cardinality, missing columns, nonfinite values, invalid topology, cancellation, clone sharing, interpolation, handedness, exact remapping, face scalar averaging, degeneracy, isolated vertices, and channel limits.

A fixed opt-in large test builds 1,000,000 vertices and 1,996,002 triangles and measures attribute setting/face normal generation and direct transfer, then compares output with the source. It also times barycentric transfer to 998,001 cell centers and checks endpoint UV/normal samples. No timing threshold is asserted; run on the target system and record measurements:

    cargo test --lib mesh_attributes
    cargo test --release --lib mesh_attributes::tests::million_vertex_transfer -- --ignored --nocapture

The public API bypasses the existing graph's smaller geometry and item limits, without changing them. This PR does not introduce a new graph Value type or node catalog entries; GUI/Grasshopper-style attribute nodes, project persistence, import/export of authored columns, automatic nearest-surface mappings, and per-corner UV seam support are follow-up integration work. No compatibility or performance claim is made without executing tests.
