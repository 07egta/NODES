# Near-linear curve chord hull shortcut

Baseline: b6e148016e1a7a6c5827b76f21647addb8bc2685. Narrow increment to the existing vendored Truck edge-to-polyline chord-only path, not the explicit fixed-count desktop preview or the independent shared B-rep edge sampler. No NURBS basis, GPU, surface subdivision, tolerance, dependency or topology API changes.

The old sampler compares positions at 0.4729 and 0.5 with the *same parameter fractions* on the chord. Nonuniform speed can require many bisections even where the geometric curve is straight. The shortcut accepts only full, forward, exactly clamped single Bézier spans (2–17 controls), finite positive moderate weights, a nonzero chord, dominant-axis ordered controls and a strict outward-rounded L1 error bound below the unchanged chord tolerance. Each control is enclosed by the convex neighbourhood of the finite chord; positive rational basis weights make the exact curve lie within the same neighbourhood. Its endpoints are evaluated and must equal the control endpoints. Closed, trimmed, reversed, angular, poorly resolved clock, uncertain, high-curvature and unsupported curves fall back to the existing sampler. This is not a certification of all existing sampler paths: legacy high-curvature probes/caps/fallback are not changed.

Related #1519 changes forced-cap probes and surface grids, #1141 changes periodic trim/seam handling. This patch adds the preflight before those loop operations; no duplicate cap/surface/seam changes. Shared file integration still needs checking. #935/#973 cover B-rep CDT/preview. Upstream vendored Truck license retained.

## Reproduce

```sh
cargo test -p solidcraft-kernel chord_hull -- --nocapture
cargo test -p solidcraft-kernel --release chord_hull_paired_timing -- --ignored --nocapture
```

Tests compare the exact current sampled path (a wrapper using the default no-certificate trait method) to the actual candidate. Dense 2,049-point error measurement is an independent sampled check; not a substitute for the control-hull proof. The manual timing uses an uninstrumented sampled-only adapter and the production wrapper, seven paired trials. Compare individual elapsed values, not a theoretical speedup. No Rust compiler or checkout network in this session; compilation, measured Rust timings and all CI must be confirmed on the head SHA. Do not report unexecuted tests as passed.

## Independent numerical reproduction (Python, not compiled Rust)

A separate binary64 Bernstein evaluator reproduced the old two-probe bisection and the new outward-rounded control-hull decision. The sampled maximum is curve-to-polyline distance at 2,049 parameter values. These are measurements of the Python model, not proof of the old algorithm's error bound or measured NODES/Rust timings.

| Case | Tolerance | Legacy segments | Candidate segments | Legacy sampled max | Candidate sampled max |
|---|---:|---:|---:|---:|---:|
| Near-linear cubic | 0.1 | 26 | 1 | 2.37394e-4 | 2.88675e-3 |
| Tiny (1e-9 span) | 1e-12 | 26 | 1 | 2.37394e-15 | 2.88675e-14 |
| Far origin (1e12) | 0.1 | 26 | 1 | 2.37498e-4 | 2.88675e-3 |
| Rational quadratic (1,8,1 weights) | 0.001 | 117 | 1 | 2.81393e-6 | 8.88889e-5 |
| High curvature | 0.001 | 90 | 90 | 8.79554e-4 | 8.79554e-4 |
| Closed cubic | 0.001 | 80 | 80 | 6.34218e-4 | 6.34218e-4 |

Python model timing on this environment, 1,000 calls per side, seven alternating AB/BA pairs, median: 525.062 ms legacy vs 21.608 ms candidate. Raw legacy ms: 447.992, 456.786, 528.676, 622.807, 525.062, 442.683, 531.221. Candidate: 21.881, 21.608, 20.270, 23.632, 19.758, 18.902, 23.122. **Do not extrapolate this to Rust performance.** The Rust benchmark is still unrun.

Review: return the actual evaluated endpoint values (including their sign-zero bits) rather than substituting control endpoints after equality; no numerical change to the bound. Manual Rust timing alternates trial order.
