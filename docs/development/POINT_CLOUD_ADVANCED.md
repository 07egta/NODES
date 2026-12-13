# Point cloud clustering, robust planes and rigid ICP

Independent CPU-side library increment for NODES. Main reference: `3fcf10c7d256823d7da57dfde5fd212e77a98422` (2026-12-07 JST).

## Inventory / overlap

The existing `src/point_cloud.rs` provides an exact balanced KD-tree, index-stable nearest and k-nearest queries, deterministic voxel centroids, statistical outlier removal, PCA plane fitting, normal estimation and unsigned deviation. Merged #307 covers its initial implementation. Open #804 changes point-cloud neighbor allocation and is **not** modified by this branch; open #806 covers attributed point clouds and sparse voxel data. Issue #167 is GPU-only and outside this scope. These algorithms preserve the existing `Point=[f64;3]`, public graph representations, `MAX_POINTS=1_000_000`, exports, and MSRV 1.88.

## New APIs

`point_cloud_advanced::euclidean_clusters(points, radius, min_points, stop)`
: Euclidean connected components, not density-based DBSCAN. Each component's ID derives from its lowest unvisited original input index; the returned vector has one optional label per input point. Components smaller than `min_points` are labeled `None`. Spatial grid uses world-origin anchored `floor(position/radius)` cells and all 27 neighboring cells. Iterating a `BTreeMap` ensures stable order without randomized map seed effects. Input order is semantically significant and exact duplicates are retained. Validated points: at most 1,000,000. Stops on the 200,000,000 candidate-pair work budget rather than hanging on extremely dense cells.

`point_cloud_advanced::detect_dominant_plane(points, options, stop)`
: Deterministically seeded RANSAC on bounded samples, followed by inlier-only PCA fit and final inlier classification in original input order. This is **dominant plane detection**, not all-planes segmentation, and a fixed set of 1–512 hypotheses is not a guarantee of finding the globally optimal plane. Strong outlier ratios, tightly packed duplicates, sparse support, or highly collinear samples can fail. The sign of the PCA normal is canonical, not sensor-oriented. The returned inliers are source indices; no points are deleted.

`point_cloud_advanced::register_icp(source, target, initial, options, stop)`
: Deterministic rigid point-to-point ICP using the existing target KD-tree, a source sampling stride, maximum correspondence distance, Horn quaternion least-squares updates, and 3D proper rotation matrix validation. Reports transform (source→target), final RMSE, correspondence count, iterations and termination. Degenerate/collinear correspondences, inadequate overlap, invalid inputs and cancellation produce errors. Maximum 100 iterations and 5 million nearest-neighbor query calls, plus the existing KD-tree traversal limits. The final RMSE is recomputed after the final update.

Both algorithms validate finite coordinates, and the cancellation callback is checked periodically. All distances use the input coordinate units.

## Search strategy

| Strategy | Strength | Limitation | NODES choice |
|---|---|---|---|
| Existing exact KD-tree | Exact nearest and k-nearest with deterministic tie resolution | Dense or degenerate neighborhoods can be expensive | Reused for ICP, PCA and statistical filtering |
| Spatial hash / voxel grid | Fast radius-cell discovery at typical nearly uniform density | Very dense cells require quadratic candidate enumeration | Ordered spatial grid for connectivity, with work cap |
| External `kiddo` crate | Specialized static nearest-neighbor layouts and optional SIMD | Version/MSRV/lockfile and dependency changes require dedicated benchmark and review | Not adopted in this PR |
| External `kdtree` crate | Convenient third-party API | Duplicates existing functionality | Not adopted |

The new code does not add dependencies and does not change `Cargo.lock`. Multithreading is **not** newly implemented in this increment: deterministic results take priority over making unsupported performance promises. A future independent profiling slice can split source correspondence ranges into stable chunks and reduce them in index order.

## Validation matrix

- Identical data / duplicates / zero radius / NaN / infinity / large coordinates
- Two connected components, an isolated outlier, cancellation, empty input
- Dominant noisy plane with 20 disconnected outlier observations; identical output across runs
- ICP translation and a known 3D rigid rotation, noisy correspondences, invalid initial scale/reflection and collinearity
- Degenerate scans, insufficient support and maximum correspondence cutoffs

Run:

```bash
cargo fmt --all -- --check
cargo test --locked --lib point_cloud_advanced::tests -- --nocapture
cargo test --locked --lib point_cloud::tests
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

**Validation state:** Source changes were authored using the GitHub connector. The execution sandbox has neither `cargo` nor `rustfmt` nor direct GitHub clone DNS; these commands have **not** been executed locally. Only merging after the PR's exact-head Linux and Windows checks pass is appropriate. There are no measured one-million-point times or memory peaks from this change.

## Limits / follow-up

The existing standalone point cloud ceiling is exactly 1,000,000 points, not larger. The graph point-list ceiling is still 16,384 items, and these new functions are pure Rust APIs, not wired graph nodes. The ICP method is local registration, not global feature matching and not point-to-plane or multi-scale ICP; substantial initial misalignment can converge to the wrong local minimum. Adaptive robust registration, CPU parallelization, more than one million points, stream-backed storage and graph node integration require separate coordination. PLY/E57, mesh repair, GPU visualization, and global space index are untouched.
