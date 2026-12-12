# Bounded nearest-seed GPU previews (#167, #169)

This independent increment complements draft #1125 (SDF, TPMS, lattice);
it does not reimplement scalar-field kernels or isosurface extraction.
The existing opt-in GPU compute crate is not linked into desktop NODES.
The separate NURBS lab evaluates a fixed curve fixture; production NURBS
sampling, mesh deformation, desktop node routing and renderer are unchanged.

## Contract

- Borrow one existing GpuEngine; use its existing device, queue, storage/readback
  buffers, uniform, workgroup size, deadline and retirement flag. A distinct
  nearest pipeline uses the same buffers exclusively. Its submit/map routine
  is local because #1125 independently refactors that routine; after integration,
  share the lifecycle helper rather than maintaining two copies.
- Each GPU invocation searches all seeds. This is a direct O(samples * seeds)
  comparison, not Jump Flooding, a distance-transform implementation for dense
  occupancy grids, a KD-tree, or exact polyhedral Voronoi/Delaunay. Grid samples
  give nearest labels/distances usable for approximate voxel Voronoi or
  thresholding. The spacing defines the resolution; no claim of exact cell
  boundaries, signed distance, occupancy accuracy or mesh topology.
- World coordinates stay f64; pack differences relative to the first seed.
  GPU local components over 1e15 or nonfinite trigger CPU fallback. A grid
  defines the first sample explicitly (not implicit voxel centres), positive
  spacing in model units and x-fastest indexing. Global indices avoid seams.
- Equal f64 distances use lowest seed index. GPU f32 ties may disagree; Full
  validates every index and distance against f64 brute-force and falls back
  for the whole tile on mismatch. SampledPreview checks <=33 samples per tile;
  unchecked labels/errors are not guaranteed. Its result must never feed
  authoritative CAD operations. Tolerance is absolute in model units, not a
  bound on unchecked samples. No physical GPU speed or energy claim.
- Limits: 4096 seeds, 16 Mi samples, 256 Mi query/seed pairs per job, 2 Mi pairs
  per tile, 1024 samples per axis. Logical host scratch cap includes 96 bytes
  per query plus 16 bytes per seed, excluding caller arrays, allocator/driver
  staging and the existing GPU allocation. GPU capacity and its original
  allocation budget are respected. Tiles stream through a callback; discard
  earlier deliveries on error/cancellation. Invalid inputs are errors, not
  silently empty geometry. Cancellation is cooperative, not GPU preemption.
- CPU-only route uses independent f64 brute-force distances and deterministic
  labels. It is a correctness baseline, not a comparison with production
  point-cloud KD-tree or CPU separable distance transform.

## Validation

From repository root:
```sh
cargo test --manifest-path tools/gpu-compute/Cargo.toml
cargo test --manifest-path tools/gpu-compute/Cargo.toml --lib hardware_matches_cpu_at_translated_points -- --ignored --nocapture
cargo run --release --manifest-path tools/gpu-compute/Cargo.toml --example nearest_grid -- --cpu-only
cargo run --release --manifest-path tools/gpu-compute/Cargo.toml --example nearest_grid -- --vulkan
cargo run --release --manifest-path tools/gpu-compute/Cargo.toml --example nearest_grid -- --dx12
```

Run on actual Intel Arc integrated, AMD and NVIDIA devices; record driver and
adapter, OS, power state and temperature separately. The example reports
100k/1M samples, wall times including packing/readback/validation, tile route
counts, logical buffer and transfer bytes, maximum absolute distance deviation
and label mismatch counts against an external full CPU run. CPU-only runs are
not hardware evidence. Rust/Naga and physical GPU execution are unverified in
the authoring environment. Keep all issues open until production integration
and hardware verification.

## Dense voxel reference and sparse distance-preview adapter

The new `nearest::voxel::distance_transform` provides an O(N) three-pass weighted lower-envelope EDT for rectangular grids with anisotropic pitch. This generalizes the cubic/unit-pitch lower-envelope approach in unmerged #1081 without depending on that PR or modifying ShrinkWrap. Consolidate the common EDT when the production library is integrated; do not merge a second desktop kernel. Distances are between sampled centres, not exact CAD boundaries. Missing targets yield positive infinity, and extreme numeric ratios/non-finite extents are rejected. Logical memory cap is two dense f64 arrays plus one-axis site/break scratch; caller mask/allocator overhead excluded. `morphology` adds ball dilation/erosion with explicit finite-domain/exterior-empty semantics; it is CPU-only. `sample_sparse_mask_distances` converts at most 4096 target voxels into local coordinates and streams through the existing bounded nearest-seed CPU/GPU path, charging seed storage against the scratch budget. It does not implement GPU dense EDT or Jump Flooding. Dense inputs use the CPU transform; no approximate CAD claim. Tests compare against independent brute force, cover anisotropic pitch, empty/full masks, boundary, tile/budget/cancellation and include an ignored physical GPU comparison. Actual physical GPU timings are unmeasured.

CPU EDT benchmark: `cargo run --release --manifest-path tools/gpu-compute/Cargo.toml --example voxel_edt -- 32 64 128`. It measures sparse single-seed and dense checkerboard grids independently at anisotropic pitch, logs elapsed milliseconds, maximum/RMS analytic error and logical allocation, and excludes the independent analytic audit from timing. CI runs the 32/64 cases in a debug build; no GPU, RSS or production speed claim.
