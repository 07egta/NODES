# #259: NURBS spline-space reduction, tolerance gate

Base main: `adc79d41f6276aca7be2c43c35664fc19396f551`.
Independent of #825 (basis, derivatives and spline-space embedding) and the
merged #863 (quadratic arc-length splitting). No changes to either PR's
implementation files. No external dependencies, no license changes. Existing
model, serialized node IDs, rendering, B-rep, intersections, Boolean, fillets,
offsets, I/O and trimmed mass properties are unchanged.

## Implementation

- `solidcraft_geom::spline_reduction::remove_curve_knot`: remove a single
  existing interior knot of a clamped positive-weight spline of degree 1–7.
- `NurbsSurface::remove_knot_checked`: remove one knot in either tensor
  direction. Global error bound over all controls; never accept rows
  separately, since changing a row's weights can alter transverse blending.
- `reduce_bezier_degree` and `NurbsSurface::reduce_bezier_degree_checked`:
  lower a single-span degree by one; transverse multi-span direction allowed.
  Preserve parameter domains and endpoints of the reduced direction.
- Reconstruct the candidate using the better-conditioned direction of the
  inverse Boehm or Bézier degree-elevation equations (larger coefficient),
  then express it in the original basis. The verification uses outward-rounded
  binary64 intervals, independent complementary coefficients, positive
  denominators and a global control-hull bound. If arithmetic is inconclusive,
  invalid or the error exceeds tolerance, return no candidate (or an explicit
  input/unsupported error).

### Position-error argument

For common nonnegative basis functions N_i summing to one, original weights
h_i, candidate weights g_i after refinement/elevation, and Cartesian controls
P_i and Q_i, let C and C' denote the two rational positions. Subtract C from
the g-weighted sum, add and subtract P_i, and use
sum N_i h_i(P_i-C) = 0. By the triangle inequality and convexity,

    ||C'-C|| <= max_i ||Q_i-P_i|| + D max_i |g_i-h_i|/g_i

where D is a diameter upper bound of the original Cartesian control hull.
The implementation uses an L1 bounding-box diameter and L1 control distances
as Euclidean upper bounds. It evaluates the exact insertion/elevation
coefficients of the represented binary64 knots with outward rounding
(`next_down` / `next_up`), rejects unbounded intermediate values and requires
positive weights. The claim is for mathematical same-parameter positions under
IEEE-754 round-to-nearest arithmetic, not derivative error, downstream
floating evaluator rounding, optimal reduction or Rhino parity.

## Executed independent reference probes (not native Rust)

Python 3.13 binary64 translation of the candidate and interval arithmetic,
including fused multiply-add, tested against 90-digit Decimal de Boor or
Bernstein evaluation. Separate deterministic seeds (25920261206 and 825259)
from the native Rust suite. Numeric error normalized by input scale:

| Probe | Cases | Position samples | Result |
|---|---:|---:|---|
| Knot insertion/removal, degree 1–7 | 1,792 | 30,464 | max normalized error 4.598e-16; max bound 1.008e-14 |
| Arbitrary curves, degree 1–7 | 896 | 6,475 | 259 accepted / 637 refused; max observed error/bound 0.687 |
| Rational quarter circle / clustered and repeated knots | 3 | 303 | max absolute radial error 1.173e-17 |
| Bézier degree elevation/reduction, degree 2–7 | 768 | 13,056 | max normalized error 2.207e-16; max bound 7.391e-15 |
| Tensor degree reduction | 1 | 289 | bound 9.057e-15 |

All evaluated accepted samples were within their reported mathematical
position bounds in the independent numerical translation. Sampling is evidence
for the implementation, not the reason the global bound is valid.

Additional cases: curve scales 1e-150 and 1e150, weights spanning 1e-100 to
1e100; row-only error test exposes a surface deviation of 16.6667 from
changing transverse weights, correctly rejected at tolerance 1.0; quarter
circle cannot be degree-reduced to a line at tolerance 1e-6, correctly rejected.

10,000 Python translated checks of a degree-2 curve took 0.583 seconds in this
environment. This is not a Rust timing or a claimed speedup. Native memory
consumption, performance, derivative/curvature error and comparison against
Rhino were not measured.

## Native validation

Public integration tests in `tests/spline_reduction_regressions.rs`: fixed
seed round trips (1,792 knot and 768 degree cases), arbitrary curve cases
(896), circle, clustered and repeated knots, corners, tensor coupling,
extreme scales/weights, malformed inputs, both tensor knot directions and
multi-span rejection. Manual release-mode throughput test is ignored by default.

    cargo fmt --all -- --check
    cargo clippy --all-targets --locked -- -D warnings
    cargo test --test spline_reduction_regressions --locked
    cargo test --release --test spline_reduction_regressions --locked -- --ignored --nocapture

The current tool environment has neither rustc/cargo/rustfmt nor a direct
repository clone path. Native compile, formatting, Clippy and tests are
unverified here; the PR remains draft until independently checked. No
workspace or workflow edits.

## Remaining limitations / follow-up

Clamped, finite positive normal weights only; no cyclic/periodic preservation,
multi-span degree reduction, general Rebuild, derivative or curvature
tolerance, or node integration. Rejection may be conservative for extreme
translations, weight ratios, or ill-conditioned spans. No claim that a rejected
candidate is impossible. Repeated reductions need cumulative tolerance
accounting; individual bounds cannot be silently reused as a total budget.

## Adaptive curve reduction in NODES

The curve node takes one position tolerance in millimetres for the whole
operation. It uses the original homogeneous data and compares positions at
the same native parameter. Each removal is checked by reinserting the knot
in interval arithmetic. Only the spans touched by that removal spend error
budget. When a knot disappears, the merged span inherits the larger of the
two bounds. Independent removals can therefore share a tolerance without
adding unrelated errors or resetting the budget on overlapping edits.

The test cases cover narrow features between preview samples, rational
arcs, repeated knots, overlapping and disjoint changes, and preservation of
the active interval on reversed trims. The position tolerance concerns the
mathematical curve. It does not bound derivative changes or rounding in
subsequent evaluation. Periodic splines require a cyclic reduction algorithm.
