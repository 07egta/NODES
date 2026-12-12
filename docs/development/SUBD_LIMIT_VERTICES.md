# General SubD control-vertex limit evaluation

Base: `e80abc7d6065e85165fdfe01c1f1674001404447`.
Related: #724 (Forms); #725 (primitives), #733 and #516 (extrusion precision) are separate work. This change does not edit the node registry, shared data types, extrusion implementation, NURBS/B-rep, renderer or dependencies.

## Mathematical scope

`Cage::limit_vertices(stop)` evaluates the limit position associated with each original control vertex, in original ID order. For smooth manifold quad rings of valence n >= 3, the position is

    (n*n*P + 4*sum(edge neighbors) + sum(face diagonals)) / (n*(n+5))

Two boundary/hard edges use the cubic B-spline limit mask (4P+A+B)/6; three or more hard edges fix a corner. Unused vertices remain unchanged in both refinement and the limit evaluator. Local differences avoid large-coordinate cancellation in the terminal stencils. A single initial refinement handles non-quad cages; existing finite crease masks are applied until their tags decay, with existing face and vertex caps and cancellation. This defines the limit of NODES's existing mixed sharpness convention, not OpenSubdiv's exact semi-sharp convention.

Vertex-link validation distinguishes a connected manifold fan/cycle from bow-ties and edges with more than two incident faces. Repeated face indices and missing/reversed crease references are rejected by this evaluator. The existing persistence reader and edit semantics remain unchanged.

Not implemented here: permanent single-edge darts (explicit error), arbitrary per-face UV/normal/tangent evaluation, derivative continuity measurements, crease-aware B-rep, limit tessellation and a dedicated node for this new API. Existing grid and true T-spline cages keep their separate exact spline paths. This does not replace the finite-level preview, and does not claim Rhino numerical parity. Large finite-sharpness cages may exceed the global refinement budget and return an error; there is no silent approximation.

## Verification

Analytic reference: 40 mm cube, vertex 0 at (-20,-20,0), exact limit (-10,-10,10). Independent Python rational arithmetic on the ordinary Catmull-Clark subdivision recurrence confirmed these results; they are not native Rust measurements or whole-surface error bounds.

| Level | Vertices | Quads | Vertex 0 x error (mm) | Raw point + quad-index bytes |
| --- | ---: | ---: | ---: | ---: |
| 0 | 8 | 6 | 10 | 288 |
| 1 | 26 | 24 | 10/9 | 1008 |
| 2 | 98 | 96 | 5/27 | 3888 |
| 3 | 386 | 384 | 5/162 | 15408 |

The payload estimate excludes Vec capacity/header, adjacency, tag storage, temporary allocations, and preview memory. It is not peak RSS.

Seven non-ignored regression tests in `src/subd/limit.rs` cover valence-three/five, boundary and unused vertices, fractional crease decay, hard corner/crease/dart handling, nonmanifold and cancellation, n-gons, translated sculpture, and refinement invariance. (Count the tests from the source; the opt-in profile is separate.)
Run:

    cargo fmt --all -- --check
    cargo test --locked --lib subd::limit::tests
    cargo test --locked --release --lib limit_refinement_profile -- --ignored --nocapture

The latter prints native timing and payload estimates across levels 0–5. Measure peak RSS separately with a suitable profiler. Native compilation, formatting, CI, and Windows UI verification were unavailable in the editing environment; do not merge before checks pass.

## Example

Open `examples/subd/winged-sculpture.morph`: box cage → top extrusion → side extrusion → two subdivision steps → mesh. It is editable using existing nodes and ports. The corresponding Rust regression builds the same cage and checks its limit positions under translation and refinement. The project file was constructed from the existing schema and node specs; it has not yet been opened or evaluated in the application.

## References

- Existing project design: `docs/development/OMEGA046_SUBD.md`.
- Catmull-Clark limit mask (standard quad subdivision), and cubic uniform spline boundary mask.
- https://opensubdiv.org/docs/subdivision_surfaces.html (public subdivision concepts; no upstream code added).
- Existing ACC approximation: `Cage::acc_patches` in `src/subd.rs`.

No external library or upstream implementation was copied.
