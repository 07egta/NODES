# Quad mesh API: structured disk remeshing and conservative partition

Base: b6adb9e7688104acc1971ac87c617ca8b9fc0699. Related: #724 (SubD cage integration and triangular Mesh limitation), #27 (mesh operations). Not a resolution of either entire issue. #889 concerns isotropic triangle remeshing; #996 / #1019 concern primitive mesh construction. They are not changed.

## What is implemented

`nodes::quad_remesh::remesh_disk` maps a single oriented, manifold, genus-zero disk with one boundary to a square by prescribing four oriented boundary vertices and arc-length coordinates. A positive uniform-weight harmonic solve supplies the interior UV coordinates. Every input UV triangle must have positive signed area. The algorithm chooses a fresh tensor grid from the target count and opposite boundary lengths, samples the original triangles barycentrically, and builds native indexed quads. This is actual resampling, not triangle pairing. The two grid directions are guided by the four corners and sides, **not** by a global principal-curvature field. The target is approximate; extreme aspect ratio and output admission may limit attainable counts.

Boundary deviations are checked using corresponding piecewise-linear boundary parameters. Interior shape deviation samples source vertices and triangle centroids and output triangle centroids at corresponding UVs. This is a sampled correspondence error, not a certified Hausdorff bound or a global self-intersection test. A chart with a hard internal feature is rejected, not smoothed across. Split such input into suitable charts before calling this API; automatic segmentation and chart stitching are future work.

`partition_triangles` is a deliberately different baseline: three quads per input triangle using shared edge midpoints and triangle centroids, including closed manifolds, and explicit sharp-edge propagation. The polygon surface is unchanged in exact arithmetic and no geometric error measurement is claimed for this path. This baseline increases face count and can inherit poor aspect ratio and many extraordinary points. It is **not** an advanced QuadRemesh algorithm and is never selected silently.

Both paths reject non-manifold edges, inconsistent winding, disconnected vertex links, duplicate/degenerate faces, invalid coordinates, unused vertices, oversized outputs and cancellation. Both validate quad corner quality, orientation and edge incidence. Reports include actual counts, quad fraction, min corner sine, min edge ratio, area coefficient of variation, interior extraordinary vertices, sharp/boundary edge counts, deviations and elapsed time. No performance or precision numbers are asserted without execution.

`QuadMesh` preserves true quads independently of legacy triangle-only Mesh; `triangulated()` is an explicit lossy view. `to_cage()` uses the existing SubD API and its own limits; a control cage is not an interpolating fit of the limit surface. No NodeKind, renderer, triangle remesh, QEM, SubD editing, BVH, dependency or persistence changes.

## License review

- NODES Cargo.toml: MIT OR Apache-2.0. Independent implementation in this module, no third-party code/dependencies added.
- [Instant Meshes](https://github.com/wjakob/instant-meshes) is a field-aligned approach with BSD-style licensing; C++ and transitive licenses need a separate audit before any reuse. No implementation imported.
- [QuadriFlow](https://github.com/hjwdzh/QuadriFlow): scalable quadrangulation; README says MIT, but [LICENSE.txt](https://github.com/hjwdzh/QuadriFlow/blob/master/LICENSE.txt) contains BSD-like conditions and an additional enhancements clause. README also describes optional LGPL Eigen paths. Do not vendor or port code without resolving the precise license and all dependencies; project requires pure Rust and prohibits GPL/LGPL code copying.
- [Rhino 9 public feature description](https://docs.mcneel.com/rhino/9/help/en-us/commands/quadremesh.htm): target quad count, adaptive size, boundary and hard-edge handling are comparison goals, not claims of equivalence.

## Verification and limits

Run:
- `cargo fmt --all -- --check`
- `cargo test --lib quad_remesh`
- `cargo clippy --all-targets -- -D warnings`
- `cargo test --release --lib quad_remesh_benchmark -- --ignored --nocapture`

Fixtures cover flat coarsening/refinement, curved disk deviation, hard feature rejection, closed partition, manifold/winding rejection, deterministic output and cancellation. The benchmark prints elapsed time and face quality; record actual measurements on Windows/Linux. Local Rust tooling and direct clone were unavailable when this draft was authored, so compilation, formatting, tests and timing are **not executed**. CI must verify before merge.

Not a general closed-surface field-aligned remesher: automatic segmentation, guide curves, curvature-adaptive metric, seamless multi-chart integer-grid parameterization, pole relocation, global collision certification, scalable UV spatial lookup, graph node and UI integration remain separate follow-up work. No Rhino quality/performance equivalence is asserted.
