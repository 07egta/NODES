# Triangle mesh BVH: performance and verification

Base: `f19b5ba7308be052fc06a8657c065667c6e0b027` (2026-12-07).
Related work: #27 / #224 (mesh contacts), #641 (mesh validation), #933 (snap),
#975 (viewport pick management). The separate comparison TriangleTree, B-rep candidate
selection, point-cloud indexing, rendering and request management are unchanged.

## Design

- Generic Bvh::new remains the widest-axis median builder. MeshIndex's triangle
  hierarchy uses cached AABB centres, eight-item leaves, eight bins on the widest
  centroid axis, surface-area split cost and bounded split imbalance.
  Median fallback covers poor splits, deep trees and nonfinite costs.
- Siblings remain adjacent and nodes are allocated left-first; no per-node
  heap allocation and no loss of f64 bounds. Retained capacity is reported, not RSS.
- Ray and box visitor traversal use an inline stack with a heap spill fallback;
  the existing ray-triangle routine and lowest-index tie rule remain.
- Nearest point uses point-to-box lower bounds and near-first traversal; ties choose
  lowest original triangle index. Degenerate triangles use segment distances.
- Region search returns sorted exact *AABB-overlap candidates*, not triangle/box
  intersection. Refit updates boxes bottom-up in O(n + nodes), verifies membership,
  and rebuilds when membership/count changes. Refit may degrade query quality after
  large deformation; caller may construct a new index.
- Index queries must use the mesh supplied to construction/refit. Count mismatch
  falls back to scan; identical count alone does not identify a mesh.
- References: https://docs.rs/bvh/latest/bvh/ (SAH, flattening),
  https://docs.rs/obvhs/latest/obvhs/ (PLOC, compressed wide BVH, dynamic update),
  https://docs.rs/parry3d/latest/parry3d/partitioning/enum.BvhBuildStrategy.html
  (binned versus PLOC). No new dependencies, no f32 quantization, no unsafe SIMD.
  No claim of numerical certification for extreme finite coordinates.

## Reproduction

```sh
cargo fmt --all -- --check
cargo test -p solidcraft-geom bvh
cargo test --test triangle_mesh_bvh
cargo test --release -p solidcraft-geom triangle_bvh_million_benchmark -- --ignored --nocapture
```

The ignored release test compares construction, 10,000 queries per kind,
refit versus rebuild and retained triangle-index capacity on 1,002,528
triangles. The median baseline uses the new query code, so this comparison
isolates builder/layout effects rather than claiming a before/after speedup
for the whole old implementation. Use /usr/bin/time -v around the benchmark
process to measure whole-process peak RSS (not index-only peak memory).
Run multiple times on the same hardware; record CPU, Rust version and timings.
Regression tests include brute-force comparison, ties, invalid membership and
refit/rebuild agreement. The root integration test also exercises the public mesh index
through the existing workspace root CI test command.

**Status:** Rust/Cargo and direct GitHub network access are unavailable in the
authoring runtime. The tests and benchmark have been authored, not executed;
no timing, speedup, or memory measurement is asserted. Keep this PR draft
until formatting, compilation, correctness and release measurements are verified.

The scoped Triangle BVH performance evidence workflow runs the geometry tests and three
release benchmark trials on BVH changes (including draft PRs), records runner details and
uploads logs. The workflow does not modify the existing CI or auto-merge settings.
