# Robust rigid scan registration
     
## Scope

This independent library API complements draft PR #947 (local Horn point-to-point ICP and segmentation), merged #307 (KD and point-cloud filters), and #804 (KD query buffer optimization). It does not depend on any unmerged PR or change the KD implementation. Unlike #947, it uses a separate centered 3x3 Jacobi SVD/Kabsch proper-rotation fit, distance gating, a fixed-cardinality trimmed objective, bounded coarse-to-fine orientation hypotheses, manual landmarks and a shared-reference multi-scan API. Before merging both implementations, review whether common numerical helpers should be unified in a follow-up; do not discard either algorithm's distinct contracts.

`scan_registration::fit_landmarks` fits explicitly matched points and reports all residuals. Its pose can seed `register_scan`. `register_many` registers each source against the same reference, builds the existing exact KD tree once, and returns results in input order. No transform is silently applied to an input. The caller must apply the resulting pose; this API does not add graph nodes, UI, new file types or persistence. Rotations have determinant +1; no scaling, reflection or unit conversion. Collinear and coincident matches are rejected.

## Robustness and limits

- Caller-supplied initial pose, plus optional 24 proper axis-permutation rotations aligned with approximate robust centers. A coarse deterministic sample ranks candidates; up to three go to a finer sample. Not unrestricted global registration or a guarantee against local minima, symmetric shape ambiguity, poor overlap, or biased input ordering.
- Exact nearest reference points through the existing API. Distance gate rejects unrelated matches; nearest-distance trimming limits outlier leverage. A fixed objective cardinality charges missing slots the gate distance. No automatic scan data deletion; many-to-one matches can remain and sampling can bias results.
- Convergence is based on a bound for sample displacement; iteration limit and stalled are distinct from converged. Metrics are evaluated at the returned pose: gate support, overlap, used count, gate RMSE, trimmed RMSE, clipped RMSE and maximum used distance. These are sampled cloud-to-cloud distances, not a continuous CAD surface error or uncertainty estimate.
- Up to 1M points per cloud, 32 sources, 4M combined points. Fine samples at most 100k. One KD tree and a conservative shared budget of 2M search callbacks (counts entry checks too; based on current KD polling contract). Cancellation is propagated through validation, fitting and query loops. Queries outside the existing coordinate domain are counted as misses. Degenerate search can exhaust the budget. There is no promise that all maximum-sized combinations finish.
- No new dependencies, KD changes, I/O, segmentation, NURBS, general Transform, GPU, global pose graph, loop closure or graph integration. Graph list limits remain unchanged. Related Issue #167 GPU work is out of scope.

## Tests and measurement

```sh
cargo fmt --all -- --check
cargo test --locked --lib scan_registration::tests
cargo test --locked --lib point_cloud::tests
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
cargo test --release --locked --lib scan_registration::tests::bench_scan_registration -- --ignored --nocapture --test-threads=1
```

The tests cover known rotation/translation, reflection residuals, planar/large-world coordinates, manual landmarks, coarse orientation recovery, multiple scans, noise and outliers, independent brute-force metric verification, reproducibility, degenerate data, invalid values and cancellation. The ignored release benchmark includes building the KD index for each trial, 100k/1M reference and source points, 20k fine samples, known pose with small initial perturbation, three runs and explicit error assertions. Record elapsed time, median, CPU, RAM, OS, rustc -Vv, exact commit, peak RSS and search counts; do not infer a speedup from this benchmark alone. Real scanner datasets, arbitrary large rotations, very low overlap and Windows performance need separate verification.

Local Rust toolchain and direct GitHub checkout were unavailable when authored; compilation, rustfmt, clippy, tests, real benchmark timings and CI were not verified. Keep draft pending checks on the exact head.

### Independent numerical cross-check (not Rust execution)

A separately implemented Python/NumPy/SciPy reference of the centered Jacobi rotation and trimmed registration was run on the same 120-point synthetic fixture. Two axis-aligned poses were recovered with translation errors below 2.4e-14 input units; the noisy fixture (20 source outliers, 10 reference outliers) retained 120 gated / 105 trimmed correspondences, with translation error 0.000406 and gated RMSE 0.002495. Across 1,000 seeded random full-rank and rank-two covariance matrices, the maximum element difference versus NumPy SVD was 2.06e-14. This checks the mathematical approach only. It does not establish Rust compilation, exact KD tie ordering, Rust test success, performance or memory behavior.
