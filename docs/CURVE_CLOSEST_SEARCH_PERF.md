# Curve Closest Point search — independent performance increment

Base: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. The actual point/derivative evaluator, degree-one path,
curve length/inversion, and node output schemas remain unchanged. Both legacy
Curve Closest Point and Curve Closest Parameter use the improved nonlinear
search.

## Method and limits

- Preserve the original knot and 129 uniform seeds. Add up to 2*degree-1
  interior samples in each undersampled active NURBS span. This is bounded by
  the existing degree/control limits, but can add work for dense knot vectors.
- Keep every apparent local minimum and endpoint. Golden-section refinement
  retains each evaluated improvement, checks cancellation at each probe, and
  stops if two interior floating-point parameters cease to be distinct.
- Legacy local refinement performs 72 distance evaluations plus a midpoint;
  the new refinement uses at most 2 + 34 + 1 = 37, with a tighter nominal
  bracket (0.618^34 versus (2/3)^36). This is not an assertion of a globally
  optimal parameter: narrow features with extreme weights can still be missed;
  rounded-distance ties are not solved here. #960 owns endpoint weight layers;
  #1285 documents other known gaps. #1119/#1686 own grouped output contracts.
  #960 changes the same function and will need a deliberate integration review.
- Reject a result if no sampled/refined distance is finite.

## Reproduce native measurements

```sh
cargo test --locked --test curve_closest_search_perf
cargo test --locked --test curve_closest_regressions
cargo test --release --locked --test curve_closest_search_perf -- --ignored --nocapture --test-threads=1
```

The native benchmark compares the pinned legacy nonlinear algorithm and the
candidate with the same point evaluator and analytic reference distances.
Timings are informational; no machine-dependent speed threshold. No local Rust
compiler or GitHub network access was available in the authoring container.

## Independent numerical model (Python, not native NODES)

Same coarse grids, golden/ternary iterations, rational Bernstein point formulas;
median of three batches of 15 calls, time per call. These are illustrative
host-side measurements, not a Windows/Rust performance claim.

| Fixture | Legacy distance error | Candidate distance error | Legacy probes | Candidate probes | Legacy ms | Candidate ms |
|---|---:|---:|---:|---:|---:|---:|
| Narrow rational cubic | 5.41469 | 6.83e-8 | 277 | 284 | 0.108 | 0.385 |
| Self crossing tie | 0 | 0 | 348 | 240 | 1.205 | 0.878 |
| Off-grid crossing branch | 1.64e-8 | 6.92e-10 | 348 | 240 | 1.272 | 0.874 |
| Closed seam | 0 | 1.11e-16 | 275 | 203 | 1.073 | 0.794 |

The narrow feature deliberately spends additional work to recover a previously
missed basin. The model evaluates outer straight spans analytically, so the
timing ratio for that case in particular is not representative of native NURBS
evaluation. Native results and CI must be separately recorded.
