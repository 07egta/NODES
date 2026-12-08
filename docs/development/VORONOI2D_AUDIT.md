# 2D Voronoi clipping audit

Base main: `29305e2b9b9015ac1143966cab004438eed03623`
Branch: `fix/voronoi2d-robust-clipping`

## Scope

Audit and improve only the ordinary bounded `Voronoi2d` cell generator in `src/generative.rs` and its regression fixtures. Preserve the node ID, input keys, centered rectangular boundary contract, 256-site limit, XY projection, duplicate-site merge policy, and output-to-input unique-site ordering. Do not change Power Diagram / Lloyd, Delaunay triangulation, 3D Voronoi, spatial predicates, or project serialization.

## Findings

- The current generator clips the rectangle against every pairwise perpendicular bisector without depending on Delaunay, which is appropriate for the existing 256-site limit.
- Half-plane membership currently depends on a rounded midpoint dot product. The repository already provides `robust_geometry::compare_squared_distances`, an exact sign predicate for represented binary64 points; use it for inside/outside classification.
- The current site order is input-stable, but clipping constraint order follows that input order. Canonicalize only the constraint traversal so equivalent seed permutations produce the same per-cell polygon geometry while output cells remain in unique input order.
- Existing tests cover two-site, collinear, thin-cell, boundary-vertex and duplicate cases. Add analytic fixtures for exact bisector ties, adjacency/shared edges, full-boundary area conservation and deterministic permutation behavior.

## Planned implementation

1. Reuse the existing exact squared-distance comparison for Voronoi half-plane classification; use a canonical pair orientation and stable linear bisector value for identical shared-edge intersections.
2. Sort clipping constraints lexicographically without reordering output cells or changing the established duplicate merge policy.
3. Add focused analytic regression fixtures for boundary clipping, duplicate XY seeds (including differing Z), collinear sites, cell adjacency, total area, and deterministic ordering.
4. Run repository formatting, check, strict Clippy, and test gates through GitHub Actions on the exact PR head. Do not merge.

## Validation status

- Source audit and existing PR review completed.
- Rust/Cargo are not installed in the authoring runtime and direct GitHub clone access is unavailable; native validation must come from exact-head GitHub Actions.
- No Delaunay changes or new dependencies are planned.

AI-generated: ChatGPT.
