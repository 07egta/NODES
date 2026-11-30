# OPEN SOURCE EVOLUTION Ω06 — planar geometry

Started 2026-11-29 JST, base `220d0c30b52ae1900881662f07766599eca42dcd`. AI: ChatGPT. No direct main updates.
Related [#232](https://github.com/07egta/NODES/pull/232) is an earlier draft for Voronoi/power-cell clipping; do not duplicate or merge it without its own CI. Preserve all node IDs and ports.

## Upstream selection (qualitative, not a measured ranking)

| Library | Intended role | Numerical contract | Cost / memory considerations | Upstream license |
|---|---|---|---|---|
| [iOverlay](https://github.com/iShape-Rust/iOverlay) | polygon union/intersection/difference/XOR, offset, slicing | integer overlay; float adapters quantize; certify grid and reject collapsed topology | event/intersection-dependent; benchmark peak allocation | MIT OR Apache-2.0 |
| [spade](https://github.com/Stoeoef/spade) | Delaunay/CDT/Voronoi adjacency | robust predicates, floating vertices; no general exact CAD construction | triangulation topology proportional to sites/edges; bulk build preferable, measure | MIT OR Apache-2.0 |
| [geo](https://github.com/georust/geo) | planar area/contains/validation, interoperability | algorithm-specific floating/robust operations; avoid geographic coordinates in CAD | broad dependency surface, avoid importing redundant algorithms | MIT OR Apache-2.0 |
| [rstar](https://github.com/georust/rstar) | R*-tree broad phase for segments/AABBs | floating bounds; exact narrow-phase tests remain separate | hierarchical index; overlapping bounds can degrade pruning | MIT OR Apache-2.0 |
| [robust](https://github.com/georust/robust) | orientation/incircle adaptive predicates | robust signs for supported coordinate range, not exact constructed intersections | inexpensive typical filter, extra work near degeneracy | MIT OR Apache-2.0 |

Current lock already contains spade 2.15.1 and robust 1.2.0; verify existing license notices and lock before making spade a direct dependency. No new dependency version should be introduced in this first slice. Other libraries remain candidates pending version-specific license and dependency verification. Do not claim performance or memory gains without measurements.

Existing nodes: Voronoi, power diagram, Lloyd relaxation, hex grids/panels, ornament and Delaunay. Existing point cloud KD-tree and certified orient/incircle predicates remain authoritative where their contracts apply.

## Work scope / handoff

First slice: bounded Spade-backed Delaunay path for larger point lists, retain the small-input path and existing result type. Verify winding, all retained vertices and locally Delaunay edges using existing certified signs. Add regression cases; no new serialized node ID.
Next: constrained polygon triangulation; region Boolean with hole/island topology; deterministic Poisson sampling; R-tree broad phase; Penrose and circle/polygon packing; samples and benchmark comparisons.

Plane bridge contract: orthonormal plane frame and explicit model-unit tolerances for projection, tessellation, quantization and reconstruction. Never label sampled polygons as exact NURBS/B-rep; a reconstructed planar face may be exact for its polygon but approximate for the original curve. Reject nonplanarity or unresolved topology rather than silently flattening an exact CAD face. XY-only legacy nodes explicitly ignore Z; do not change that silently.

Validation required: fmt, check, clippy -D warnings, tests and Linux/Windows CI with locked dependencies. The current chat environment lacks cargo and direct git networking; no local compilation or performance measurement has been performed. GitHub connector writes only to a focused branch; keep draft until verification.

## Implementation checkpoint

Added a Spade 2.15.1 direct dependency already present in Cargo.lock, without a new registry version. Above 256 input points the node uses the bounded 4096-site bulk path. For large input, only exactly equal XY coordinates (signed zero canonicalized) are merged, unlike the legacy normalized 1e-9 distance policy; the node description states this. Z is projected to zero. Stable bulk loading is non-interruptible within the library call; cancellation is checked before/after and during audits. The local audit checks positive winding, unique faces, retained vertices, oriented paired edges, certified incircle for interior edges, Euler count and a single convex boundary cycle. It is not a global intersection certification. Existing <=256 path is unchanged. Added three regression tests for grid area, duplicate/degenerate/invalid/cancelled input, and illegal diagonal. Tests not executed here. Need fmt/clippy/locked cargo CI; no new performance or memory claims. Existing upstream dependency notice inventory needs confirmation for direct use.
