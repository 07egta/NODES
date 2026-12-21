# Arc-length table and batch inverse performance

Refs #259, #405 (partial; neither issue is closed). Base main: `f19b5ba7308be052fc06a8657c065667c6e0b027`.

## Design and boundaries

- Keep the existing five-point Gauss–Legendre quadrature, mandatory knot/helix breakpoints, adaptive comparison of a whole interval against its two halves, depth/work limits, and degree-one rational closed form.
- The default absolute and relative estimate tolerances remain 1e-9. `CurveGeometry::length_table_with_tolerance` accepts finite, nonnegative tolerances no larger than those defaults, with at least one positive. A stricter request can consume additional work or fail; it is not a formal certified error bound and does not change the fixed inverse parameter resolution. Existing scalar-only quadratic certificate and short-clock/chord/polygon refusals remain in place.
- Compensated cumulative addition retains small accepted lengths; inverse lookup uses the actual preceding prefix and returns stored parameters at exactly represented internal boundaries. Degenerate subdivision and nonfinite total refuse.
- Expand the existing #863 bracket-checked Newton predictor beyond quadratic NURBS. Accept only a two-sided quadrature bracket no wider than the legacy 42-step bisection interval. Otherwise use the legacy bisection comparisons. The bracket is with respect to the existing local quadrature estimate, not a proof of the true arc integral.
- A curve-bound traversal cursor reuses up to 42 identical midpoint quadratures per leaf, keyed by exact parameter bits and leaf index. No global cache, dependency, synchronization, saved-file or component schema change. Curve Divide / Divide Length use the cursor and retain endpoint, closed-seam, output-count, and cancellation behavior. This cache does not approximate curve points or share entries across geometries.

## Existing work audited

#863 (quadratic inverse acceleration), #727/#732/#748/#749 (arc-length rejection and scalar certification), #754 (scalar trim certificate), #426 (tangent at length), #560 (chord division), #886 (Curve/Surface node semantics), #961/#965/#977 (tangent/normalized NURBS evaluation), #825 (shared basis). No dependence on unmerged PRs. Parallel changes to the same source file may require a normal rebase; curve intersection, NURBS basis/jet evaluation, common cache, and surface integration are intentionally untouched.

## Independent numerical model, not product timing

A Python binary64 translation of the old 42-step inverse and new guarded predictor was run using the analytic speed of the rational cubic parabola
`C(v) = (v, a*(v-1/2)^2, 0)`, `v = k*t/(1-t+k*t)`. The analytic arc primitive is evaluated separately from the quadrature. Counts include evaluations of speed at quadrature nodes and Newton predictors; they do not include table construction and are not a measure of native application FPS or wall-clock speed.

| Case | Interior queries | Legacy speed evaluations | New speed evaluations | Maximum absolute arc residual |
|---|---:|---:|---:|---:|
| a=1, k=1, full | 511 | 107100 | 16200 | 5.44e-15 |
| a=32, k=4, full | 511 | 107310 | 16780 | 3.69e-13 |
| a=32, k=4, full | 4095 | 859950 | 134376 | 3.71e-13 |
| a=32, k=0.25, reversed trim 0.83 to 0.17 | 511 | 107310 | 15772 | 2.01e-12 |

For the 4,095 interior targets the analytic-speed evaluation count fell by approximately 84.4% (6.40x fewer evaluations). For the default-versus-strict tolerance on the ordinary parabola, accepted leaves increased from 8 to 16 (1e-12 absolute and relative). On a single leaf, reuse of the bisection midpoint evaluations alone decreased counts from 107310 to 86835 (19.1% fewer), with bit-identical results. Nine full, reversed and trimmed analytic cases were checked. A second independent SciPy rational B-spline model tested 36 deterministic random curves of degrees 3, 4, 5, 8 and 12 with 2304 targets: 2282 fast brackets accepted, no accepted parameter differed from legacy bisection by more than twice its interval width. These are model results, not Rust execution or exhaustive certification.

## Product-side verification

The added Rust regressions check analytical straight and circular curves, rational cubic parabola length and inverse in both directions and trimmed intervals, multiple spans/repeated knots, stationary points, a constant-speed helix, strict tolerance and compensated accumulation, cancellation/invalid lengths, predictor acceptance versus bisection, and deterministic reduction of repeated quadrature work.

Run in the repository:

```sh
cargo fmt --all -- --check
cargo test --lib arc_length_batch_tests
cargo test --lib arc_inverse_tests
cargo test --lib checked_arc_estimate_tests
cargo test --release --lib benchmark_cubic_arc_inverse_4096 -- --ignored --nocapture
```

The last command is diagnostic and compares inverse algorithms on the same table, not a flaky timing gate. The development container has no Rust compiler or Git network access; GitHub connector writes succeeded, but native compilation, formatting, strict Clippy, Windows and Linux CI, and native timing have not yet been verified. Keep this PR draft until the exact head passes the relevant checks.

## Known limits

Five-point partial integration remains an estimate. Very uneven weights and near-unresolvable clocks can still fail or require subdivision; do not substitute a preview length or claim certified general arc accuracy. Scalar integration accuracy is improved by tighter optional budgets and compensated summation; a general scalar-length wall-clock speedup is not claimed. Existing node divisions remain capped at their current limit; the internal benchmark uses 4096 subdivisions without changing that user-facing cap.
