# Local point-cloud normal estimation

Base: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`. Existing public API, graph node, original order, KD-tree traversal,
shared visit budget, input limits, canonical sign and cancellation remain unchanged.
Only the local fit changes. #804 owns neighbor scratch reuse and touches the same
function: reconcile the one changed fit call when integrating, do not replace
its search optimizations. #947 owns plane detection and ICP; no dependency on it.

For k >= 5, use query-relative scaled coordinates, median nonzero neighbor radius
and inverse-quartic distance weights. Perform two bounded residual IRLS iterations
using Tukey bisquare weights and MAD (median absolute deviation); retain the last
valid plane if refinement is degenerate. Smaller support keeps the previous PCA.
Reuse the existing symmetric eigensolver, rank/ambiguity threshold and canonical
dominant-axis sign. No global orientation or scanner viewpoint inferred. No new
dependencies, codec, BVH, KD-tree or registration changes.

## Independent fixtures and timing

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
cargo test --release --locked --test point_cloud_normal_regressions -- --nocapture --test-threads=1
```

The integration test prints end-to-end elapsed milliseconds and mean/max unsigned
angular error against analytic surfaces. Baseline reconstructs old unweighted PCA
using the public nearest-neighbor API (per-query visit counter, not identical
batch accounting); both include building the tree. Timings are informational,
not performance assertions. For reproducible performance claims run repeated
release trials on the same machine, record SHA, CPU/OS and compiler. The error
oracle does not assume a global orientation.

Independent Python/NumPy float64 prototype (single OpenBLAS thread; brute-force
distance/index sorting, LAPACK eigensolver, k=24; one run; not native Rust or KD-tree
timing). Plane 625 points, plane with 64 elevated contaminants (625 inliers
scored), nonuniform paraboloid 625, Fibonacci sphere 1000. Values from the
independent prototype, not from the proposed implementation:

| Shape | PCA mean / max (degrees) | Robust mean / max (degrees) | PCA / robust elapsed (ms) |
| --- | ---: | ---: | ---: |
| Plane | 0.00000031 / 0.00000191 | 0.00000026 / 0.00000209 | 56.91 / 182.01 |
| Contaminated plane | 1.75039 / 4.22744 | 0.00000029 / 0.00000191 | 72.19 / 208.94 |
| Nonuniform paraboloid | 0.792819 / 8.41072 | 0.933879 / 7.34097 | 57.87 / 185.55 |
| Sphere | 0.677185 / 2.16562 | 0.448574 / 1.39695 | 128.09 / 333.79 |

The prototype computes acos(abs(dot)), while Rust uses atan2(cross magnitude,
abs(dot)) to avoid precision loss near zero; floating-point grid ties may differ.
No true normal exists for arbitrary off-surface outliers, so they are not scored,
but their returned normals are checked for finiteness and unit length.
The robust method costs extra arithmetic and can increase mean error on uneven
curved samples, as measured above. It is not a curvature-adaptive quadratic fit,
global orientation, or guarantee against high contamination, sharp features or
strongly anisotropic sampling. A degenerate initial fit remains an error.
The authoring environment has no Rust toolchain or direct repository checkout;
native timings and exact candidate CI must be recorded before merge.
