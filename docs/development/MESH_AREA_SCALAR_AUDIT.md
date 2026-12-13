# Scalar MeshArea analytic audit

Base: main `b6e148016e1a7a6c5827b76f21647addb8bc2685`. Scope: the existing `NodeKind::MeshArea` scalar Number output only. No production code, topology, triangulation, native B-rep integration, centroid, evaluator, persistence, or workflow edits.

## Source contract

- `src/engine.rs`: MeshArea dispatches to `mesh_fabrication::run_item`.
- `src/mesh_fabrication.rs`: MeshArea returns one Number from `area_center(...).0`. It sums unsigned indexed triangle areas. Repeated-index, coincident and collinear triangles contribute zero; a mesh with no faces returns zero. Positive duplicate faces count separately, not as a union.
- `raw_check` rejects an invalid face index or any nonfinite/out-of-range vertex (including unused vertices); the coordinate limit is inclusive +/-1e9. The node returns Err rather than partial area. Cancellation is checked on nonempty input.
- Quads are represented by two explicit triangles in the fixtures. No quad constructor, tessellator, topology audit, volume or B-rep area is invoked for these direct fixtures.
- One real Box -> MeshArea graph with an edit checks current evaluator routing, output shape, and an analytic cube result independent of the direct item tests.

## Oracle and error logging

Run `cargo test --locked --test mesh_area_scalar_contract -- --nocapture` to print expected, actual, absolute and relative errors for every finite area (relative error omitted for zero). Nonzero ordinary cases gate at 2e-12 relative, without an absolute floor. Exact-zero cases gate at zero. This is a fixture tolerance, not a general product tolerance or a certified numerical guarantee.

| Case | Analytic area | Independent arithmetic replay | Absolute error | Relative error |
|---|---:|---:|---:|---:|
| Oblique right triangle | sqrt(2) | 1.4142135623730951 | 0 | 0 |
| Tilted 3 x 6 rectangle, AC or BD diagonal | 18 | 18 | 0 | 0 |
| Cube, side 7 | 294 | not run | pending | pending |
| Cube, side 11 | 726 | not run | pending | pending |
| Perpendicular 3 x 3 legs, scale 1e-6 | 4.5e-12 | 4.5e-12 | 0 | 0 |
| Scale 1 | 4.5 | 4.5 | 0 | 0 |
| Scale 1e6 | 4.5e12 | 4.5e12 | 0 | 0 |
| Scale 2^26 | 20266198323167232 | 20266198323167232 | 0 | 0 |
| Scale 2^-20, offset 2^29 | 4.092726157978177e-12 | 4.092726157978177e-12 | 0 | 0 |
| Extreme scale 1e-90 | 4.5e-180 | 0 | 4.5e-180 | 1 |

Replay means JavaScript binary64 arithmetic using the pinned source's edge differences, cross product, sqrt(dot) and unsigned sum; these are **not Rust/NODES execution results**. References are independently derived from perpendicular leg lengths, rectangle dimensions, or 6*s^2. Native fixture output and Windows/Linux CI remain to be established. Graph and malformed-input cases have not been executed locally.

The extreme-scale case intentionally does not gate relative accuracy: squared cross components underflow even when the true area is representable. It logs the residual and requires a finite nonnegative result, but does not freeze the incorrect zero as a desired result. A scale-safe norm would require a separate reviewed change, especially because the helper also computes MeshCenter. Input quantization after extreme translations is a different issue; the translated fixture uses dyadic coordinates exactly representable at its offset.

## Coordination

- [#461](https://github.com/07egta/NODES/pull/461) (closed): prior per-face edge/centroid fix and helper-level stray-vertex, far-face and validation controls; those tests already exist on this base. This audit tests the existing scalar node and explicitly different geometry.
- [#1246](https://github.com/07egta/NODES/pull/1246) (open): separate proposed typed area/volume centroid lanes and sparse-tree contracts; do not use its unmerged solve API or change multi-output behavior.
- [#987](https://github.com/07egta/NODES/pull/987), [#991](https://github.com/07egta/NODES/pull/991): closed-shell kernel mass/performance work in crates/sc-geom; untouched.
- [#723](https://github.com/07egta/NODES/pull/723): mesh node/section and topology changes; untouched.

Relevant PR searches and changed paths inspected; no claim of exhaustive inspection of every concurrent branch. The new integration target is independent. No Rust compiler, cargo, rustfmt or direct GitHub clone network in the local execution environment; formatting/build/test are unverified locally. Existing Check workflow includes all-target tests. Do not merge without reviewing the exact-head CI result.
