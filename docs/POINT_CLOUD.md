# Point cloud / reverse engineering (Ω14, phase 1)

## Scope

Independent Rust point-cloud kernel; no new third-party dependencies or copied upstream source. Existing point-cloud code is extended in place. XYZ input and output are stream/byte APIs; file-picker integration is not included. The six new graph adapters use branch-wise point lists and the existing 16,384-item graph limit. The standalone kernel accepts up to 1,000,000 XYZ points, 128 MiB of input and a shared 200-million KD visit budget per batch. Degenerate searches can still exceed the budget and return a diagnostic; this is not a million-point performance guarantee.

| Node | Output |
|---|---|
| CloudVoxelCentroids | Point list |
| CloudStatisticalFilter | Point list |
| CloudEstimateNormals | Unit normals represented as point values, in input order |
| CloudPlaneDeviation | Absolute orthogonal residuals to a least-squares plane |
| CloudDirectedDeviation | Directed nearest reference point distances |
| CloudDeviationRms | RMS of unsigned distances |

All distances are in input coordinate units; no implicit conversion. A PCA normal has a deterministic sign, not globally consistent scanner-oriented normals. Near-collinear/isotropic neighborhoods are rejected. Nearest sampled-point distance is not exact distance to a continuous CAD surface. Registration, sensor calibration, sampling density, and uncertainty must be independently assessed. RMS and maximum are descriptive error metrics, not confidence intervals.

## Validation

```sh
cargo test --locked --lib point_cloud::tests
cargo test --release --locked --lib point_cloud::tests::bench_million_point_cloud -- --ignored --nocapture
```

The ignored benchmark reports KD build and million-query wall time, visits, and a lower bound for owned point and KD buffers (not process peak RSS). For peak memory on Linux, run the already-built test executable with `/usr/bin/time -v`; on Windows use a process working-set profiler. Record CPU, RAM, compiler, build profile, point distribution, warm/cold runs and actual measurements. No benchmark result is asserted here.

## Remaining

- Packed shared point-cloud graph value and bounded import/export UI; LOD/GPU point rendering.
- PLY and LAS schema/attribute support; independent octree/radius queries and clustering.
- Deterministic robust RANSAC; sphere/cylinder fits; rigid ICP with convergence/degeneracy reporting and multiscale scan fusion.
- Oriented normals, screened Poisson and topology-checked mesh reconstruction.
- NURBS approximation with trim/topology validation and hold-out errors; signed model deviation and heatmap.
- Evaluate candidate dependencies (kiddo, poisson_reconstruction, PoissonRecon, las, ply-rs) for exact version licenses, MSRV 1.88 compatibility, dependency costs, and regression coverage before adoption. Do not silently raise the workspace MSRV or claim a reconstructed mesh is a precise B-rep.
