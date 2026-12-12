# Point-cloud downsampling

Scope: existing world-origin voxel centroid node and CPU library downsampling only.
The graph's existing Point list contract and MAX_ITEMS remain unchanged.
The library supports up to MAX_POINTS (1,000,000). No renderer, KD tree,
normal estimation, registration, codecs, dependency or persistence changes.

## API

- `point_cloud::voxel_centroids`: existing API; compensated local sums.
- `point_cloud::downsample::voxel_representatives`: ordered occupied cells,
  centroid, count, and original index nearest the centroid. Original attributes
  can be gathered by the index; centroid positions have no fabricated attributes.
- `point_cloud::downsample::sample_count`: deterministic Morton-order rank
  strata, min(request, input length) unique original indices, zero allowed.
  Spatial coverage is approximate and density-proportional, not uniform-area
  sampling or optimal Hausdorff minimization. Duplicate locations remain valid.

For a fixed ordered input, results are reproducible. Voxel ties are resolved by
position then original index. Floating-point centroid roundoff can differ when
input order changes. Identical duplicate coordinates use the original index tie.
Grid coordinates follow floating-point floor of position / pitch; quotients
with absolute floor >= 2^52 are rejected (previously silently rounded).
Cancellation is polled in loops and before/after the bounded Morton sort.
BTreeMap voxel grouping is O(n log c) with O(c) memory; fixed count sorting is
O(n log n) with O(n) memory. No graph nodes for the new APIs are registered here;
attribute model integration is separate from #806.

## Independent reference measurement (not NODES Rust execution)

1000 x 1000 plane, coordinates x/128, y/128, z=0; input count 1,000,000.
Voxel pitch 0.125; target count 10,000. Independent NumPy 2.3.5 / SciPy 1.17.0
reference on Linux x86_64, AMD EPYC 9V74. Voxel integer keys, bincount centroids,
lexicographic representative tie, interleaved 21-bit Morton keys, midpoint ranks;
SciPy cKDTree exact nearest sample queries. All output-to-analytic-plane errors
zero. Three wall-clock sampling-only measurements, median, excluding distances.

| Mode | Points | Reduction | Source-to-sample RMS | Maximum | Median ms (Python/NumPy only) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Centroid | 3969 | 99.6031% | 0.050719914882 | 0.082864075920 | 22.207 |
| Representative | 3969 | 99.6031% | 0.050991152725 | 0.088388347648 | 90.495 |
| Fixed count | 10000 | 99.0000% | 0.037531315863 | 0.108815533416 | 123.097 |

These are directed discrete sample distances in input units, not continuous
surface/Hausdorff error or a measured Rust speedup. The Rust fixture verifies
against these independent expectations and prints median sampling duration.

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --test point_cloud_downsample
cargo test --release --locked --test point_cloud_downsample million_point_downsample_measurement -- --ignored --nocapture --test-threads=1
```

Local Rust toolchain unavailable and direct clone DNS failed. Rust formatting,
compilation, tests, timings and target-SHA CI must be verified before merging.
