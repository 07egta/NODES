# 2D Voronoi clipping audit

Base main: `29305e2b9b9015ac1143966cab004438eed03623`
Branch: `fix/voronoi2d-robust-clipping`

## Scope

Audit and improve only the ordinary bounded `Voronoi2d` cell generator in `src/generative.rs` and its regression fixtures. Preserve the node ID, input keys, centered rectangular boundary contract, 256-site limit, XY projection, near-duplicate merge policy, and output-to-input unique-site ordering. Do not change Power Diagram / Lloyd, Delaunay triangulation, 3D Voronoi, shared geometry predicates, or project serialization.

## Findings

- The existing generator clips the rectangle against every pairwise perpendicular bisector. This direct half-plane method is sufficient for the existing 256-site limit and does not need Delaunay.
- Half-plane membership previously depended on a rounded midpoint dot product. The repository already provides `robust_geometry::compare_squared_distances`, an exact sign predicate for represented binary64 points.
- The previous clipping constraint order followed the input seed order. This could change polygon vertex/intersection rounding when the same sites were permuted.
- The previous normalized area cutoff (`1e-16`) rejected some valid positive-area sliver cells even when their polygon remained representable.

## Implementation

- Use the existing exact squared-distance predicate for inside/outside classification. Keep floating arithmetic only for constructing the intersection coordinate.
- Canonicalize the site-pair orientation and each crossing edge's endpoint order before computing an intersection. This makes the two neighboring cells calculate the same represented shared-edge point.
- Sort only the clipping constraints. Preserve the first occurrence order of unique input sites in the returned cell list.
- Canonicalize signed zero in normalized XY coordinates, reject non-finite XY coordinates, and preserve the established near-duplicate tolerance (`d² <= 1e-18`); Z remains intentionally ignored.
- Replace the absolute normalized area cutoff with a finite, strictly-positive area check. Degenerate/zero-area cells still fail; representable positive-area cells are retained.
- Keep the existing shared `clip_half_plane` used by Power Diagram / Lloyd unchanged. No Delaunay, Power Diagram, Lloyd, 3D, dependency, node-port, or serialization changes.

## Regression fixtures

- Existing unit fixtures remain for two-site partitioning, duplicate XY seeds with differing Z, collinear sites, thin-cell corners, boundary-vertex deduplication, and cancellation.
- New unit fixtures cover four seeds at the rectangle corners, expected four-cell adjacency (including point-only diagonal contacts), positive-area cells below the former cutoff, and repeat/permutation determinism while preserving output order.
- The existing 3x1 thin-rectangle graph fixture in `tests/generative_tests.rs` drives a 3x1 RectGrid into Voronoi2d and PowerDiagram2d, then checks expected cell bounds, CCW closed curves, repeated evaluation equality, and total area 1000.
- That 3x1 fixture checks that an unweighted Power Diagram describes the same cells as Voronoi2d within `1e-9`, matching the tolerance used for the absolute bounds. The two nodes keep separate clipping arithmetic (Power Diagram retains the shared midpoint-based `clip_half_plane`, as required above), so last-bit-identical coordinates are not an invariant.
- A new 2x2 graph fixture checks four-cell bounds, CCW closed curves, shared-neighbor edges, repeated evaluation equality, and total area 100.
- Follow-up unit coverage checks a thin cell's shared endpoints directly and a translated interior cell against its six actual neighbors, using unit-scaled tolerances and cyclic-order-independent one-to-one vertex matching.

## Independent exact-rational check

A temporary Python standard-library `fractions.Fraction` half-plane oracle (not committed and not a Rust execution) checked the analytic fixture expectations:

- 2x2 sites in a 10x10 rectangle: cell areas 36, 24, 24, 16; total 100.
- Four seeds at the corners of a 10x8 rectangle: each cell area 20; total 80.
- A boundary sliver for a 100000x0.01 rectangle: positive world area approximately `5.500000042957254e-7`, normalized area approximately `5.5000000429572536e-17`, with exact total area 1000. This is below the old `1e-16` normalized cutoff but above zero.

The rational check validates these mathematical fixtures only. It does not execute the Rust implementation or replace the required CI.

## Validation status and handoff

- Source audit and existing PR review completed. The related merged PR #232 and predicate PR #193 were inspected.
- Rust/Cargo are not installed in the authoring runtime and direct GitHub clone access is unavailable.
- GitHub Actions Check must pass on the final exact PR head on Linux and Windows, including fmt, check, strict Clippy, all tests, and release build. Any final commit invalidates earlier-head CI evidence.
- Keep this PR Draft; do not merge. If CI exposes formatting or compilation issues, fix them on this branch and wait for the new exact-head run.

AI-generated: ChatGPT.
