# Scalar rational curve length: embedded 7/15 quadrature

Start main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. This complementary Draft is stacked on #1770 at `732195f4c40e3766ca876ec6096df24036a3a8f9`, rather than duplicating the polynomial quadratic fast path or modifying its branch. #1002 owns the arc-length table/inverse; #754 owns extreme rational scalar certificates; #1282 owns inverse fixtures. No changes to these implementations.

## Method

Share seven Gauss nodes with the 15-point Kronrod estimate; evaluate each active knot interval separately, using the existing derivative API. Accept with a quarter of the legacy mixed estimated tolerance, depth 12 and trial budget 6000 speed evaluations. This is an error estimator, not a formal certificate. Existing chord/polygon witnesses remain authoritative; on inconclusive trials, numeric failures or contradictions, the legacy scalar route runs. Cancellation propagates. Failed trials may add up to 6000 samples to the legacy path; not every eligible curve is guaranteed faster.

Dispatch only for full clamped, canonical unit-clock, degree 2–3 nonperiodic rational NURBS with weights 0.5–1, moderate coordinates and compatible local control edges, resolved knot spacing and at most 128 candidate spans. Unweighted curves (including #1770), degree-one lines, trims, shifted domains, high degrees, periodic curves, strongly varying control nets and extreme weights keep their established paths. No changes to `length_table`, `gauss`, `refine`, length-to-parameter inverse, basis, dependencies, or saved format.

## Numerical model results

Independent Python reproduction of the existing Gauss rule and embedded rule, using analytic rational Bernstein derivatives (not the NODES derivative implementation) and 60-digit mpmath references. These are model evaluations and errors, not Rust product or Windows timings.

| Curve | Reference length | Old speed samples | New speed samples | Old absolute error | New absolute error |
|---|---:|---:|---:|---:|---:|
| Degree-one line | 13 | 0 | 0 | exact | unchanged |
| Quarter circle r=3 | 4.71238898038469 | 35 | 15 | 9.77e-14 | 8.88e-16 |
| Rational cubic | 3.91010913027174069265582715194895518 | 75 | 45 | 2.02e-13 | 4.44e-16 |
| Quarter ellipse 1000:1 | 1000.003897026172 | 235 | 235 (fallback) | 2.72e-10 | unchanged |

Cubic controls: (0,0,0), (1,0,0), (2,1,0), (3,2,1); weights 0.8, 1, 0.9, 0.7. For independent reproduction, form Bernstein basis B_i(t) and D=sum B_i w_i, X=sum B_i w_i P_i; integrate norm((X'-X D'/D)/D) on [0,1]. Ellipse reference: 1000 E(1-10^-6), complete elliptic integral in parameter notation. The high-curvature ellipse exceeds the edge-scale gate so it performs zero extra quadrature evaluations before falling back. Rust fixtures also cover reversed directions, multiple spans, severe weights, trims, shifted clocks, cancellation and bounded trial work.

## Verification commands

- `cargo test --locked scalar_rational_length -- --nocapture`
- `cargo test --release --locked benchmark_scalar_rational_length_vs_table -- --ignored --nocapture`
- `cargo fmt --all -- --check`
- `cargo clippy --all-targets --locked -- -D warnings`
- Full Linux/Windows CI.

The local environment lacks both a Rust toolchain and direct GitHub clone access. Native compile, rustfmt, Clippy, tests and release timing are not claimed. Keep in Draft pending CI and native benchmarks.
