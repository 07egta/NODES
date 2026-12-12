# Scalar-only arc-length fast paths

Base: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. Related #259 / #405, partial; no issue closure.
#1002 owns the adaptive arc table, inverse and division; #981 owns derivative
evaluation; #754 owns scalar certification for weak weighted trims. This patch
adds a separate scalar geometry shortcut before the existing `length_value`
flow, not a change to those algorithms. Concurrent #1770 owns polynomial
quadratics, so this draft explicitly excludes degree two from its polynomial
shortcut. Both drafts touch the scalar entry point; combine the two guards
when integrating, rather than replacing either implementation.

## Scope and safeguards

- Degree-one, general NURBS, ellipses, spiral/skew helices, weak weights,
  trimmed NURBS, shifted/narrow knot clocks, and uncertain geometry retain
  the existing integrator and guards. No changes to `length_table`, `gauss`,
  `refine`, `LengthTable::parameter`, storage, or node registration.
- For full normalized degree-three-or-higher polynomial Beziers, use the chord/polygon length
  bracket only with relative gap <= 1e-12. For circular rational quadratic
  Bezier chains, validate the endpoint weights, knot structure, middle
  control and circle relation; an ideal middle-control perturbation
  changes length by at most twice its displacement. Far offsets, tiny
  angles, noncircular controls and unusual clocks fall back.
- Constant-radius circular helices use constant speed times active interval,
  only after axis/radius checks at 32 machine epsilons. This includes trimmed
  and reversed helices. Conservative scale limits and cancellation checks
  protect the fast route. These are numerical geometric checks, not
  directed interval certificates.

## Independent analytic-speed model (not native Rust timing)

The original five-point Gauss rule and recursive acceptance test were modeled
in Python. Circular speed was independently computed from rational Bernstein
derivatives; other speeds are analytic. Counts are modeled speed evaluations,
not a measurement of the NODES executable. The candidate fast paths use zero
quadrature evaluations; fallback counts are unchanged.

| Case | Reference length | Baseline absolute error | Baseline -> candidate speed evaluations |
| --- | ---: | ---: | ---: |
| degree-one segment | 5 | 0 (analytic) | 0 -> 0 |
| quarter circle r=24 | 37.699111843077517 | 7.82e-13 | 35 -> 0 |
| quarter circle r=1e-6 | 1.5707963267948965e-6 | 1.49e-16 | 15 -> 0 |
| collinear cubic | 3 | 0 | 15 -> 0 |
| parabola y=100t² | 100.01622866918022 | 8.38e-13 | 175 -> 175 |
| 100-turn circular helix r=.01, rise=2 | 6.5938166189512311 | 8.88e-16 | 12000 -> 0 |

Analytic references are Euclidean chord, radius times angle,
`0.5*hypot(1,200)+asinh(200)/400`, and `hypot(2*pi,2)` respectively.
The model is not proof of product accuracy, and speed-evaluation counts
are not wall-clock speedup ratios.

## Reproduction

```sh
cargo test --locked scalar_length_fast
cargo test --release --locked scalar_length_benchmark -- --ignored --nocapture --test-threads=1
```

The ignored benchmark compares the original table computation with the new
scalar method for these ordinary cases and prints sample counts, elapsed
durations and absolute error. Native Rust compilation, formatting, Clippy,
timing and Linux/Windows CI are not claimed from the local environment
(no Rust toolchain or direct GitHub clone connectivity). Keep as Draft
until exact-head CI and native performance evidence are available.
