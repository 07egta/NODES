# Scalar arc-length quadrature (independent draft)
 
Base: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. The scalar length path alone may use an embedded Gauss 7 / Kronrod 15 estimate on screened, full-domain, clamped, degree 2/3, modest-weight NURBS. It reuses the seven Gauss samples in the fifteen-point estimate. All knot breaks are retained; the tolerance is half of the legacy absolute + relative tolerance. No derivative implementation, inverse parameter lookup, arc-length table, linear exact path, or certified quadratic fallback is changed.

This is a numerical heuristic, not a certificate. The control polygon screen, speed range, finite values, cancellation, depth (8) and optional work budget (50,000) are deliberate fail-closed selection rules. Uncertain results and existing chord/polygon contradictions revert to the original scalar path. The optional attempt can add work on curves that pass preflight but later fall back; no universal speedup is claimed. Extreme weights, tiny native clocks, trims, periodic curves, and higher degree use the old path.

## Independent numerical model (not Rust runtime)

A local Python double-precision implementation of the two quadrature rules and rational Bézier / de Boor speed, compared with analytic values or 70-digit mpmath integration split at knots/stationary-region midpoint. The independent model does not reproduce the full NODES evaluator or timing. Absolute errors rounded.

| Fixture | Reference | Old speed calls | Candidate speed calls | Old abs error | Candidate abs error |
|---|---:|---:|---:|---:|---:|
| Line (3-4-5) | 5 | 0 (existing exact path) | 0 | 0 | 0 |
| Quarter circle, r=4 | 6.283185307179586 | 35 | 15 | 1.3e-13 | 8.9e-16 |
| Rational cubic | 3.406868496716087 | 115 | 105 | 2.2e-12 | <1e-15 |
| Nonuniform rational cubic | 5.235169313427547 | 185 | 135 | 9.9e-13 | <1e-15 |
| Near stationary quadratic | 1000.0000000040504 | 35 | 35 (preflight fallback) | 2.6e-9 | same |

The reference controls, weights, knots and tolerances are in the colocated Rust tests. The multi-span reference uses rational de Boor point and first derivative with 70-digit arithmetic; the single span uses the Bernstein rational derivative with the quotient rule. The high curvature curve has velocity (0.002t, 2000(1-2t)), integrated at high precision on both sides of t=0.5.

## Native verification

Run `cargo test --locked --lib scalar_quadrature -- --nocapture` and `cargo test --locked --release --lib scalar_quadrature_wall_clock -- --ignored --nocapture --test-threads=1`. The first command compares actual legacy-table and scalar results, exact derivative evaluation counts for successful legacy trees, both orientations, refusal routing and cancellation. The ignored benchmark reports ns/op and counts for each fixture, not a flaky wall-clock assertion. Record CPU, Rust version and actual run results; local Rust/Cargo and Git checkout were unavailable when authored. Windows/Intel measurements and full CI are not yet established.

Related drafts #1002 (table/inverse), #754 (directed certification), #981 (derivatives), #825 (basis), #1282 (inverse tests). The scalar entry insertion may need a small textual reconciliation if #754 lands first; no changes to those algorithms or branches. Do not merge this draft automatically.
