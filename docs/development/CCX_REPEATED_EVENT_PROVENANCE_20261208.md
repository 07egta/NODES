# CCX repeated-event provenance audit

Baseline: `main` at `29305e2b9b9015ac1143966cab004438eed03623` (2026-12-08).

Scope: an independent repeated-visit reproduction for the existing Curve-Curve (CCX) node. This increment adds one executable characterization test, its hand-derived fixture, and this audit. It does not change the intersection solver, NURBS/B-rep kernels, node registry, output-port model, evaluator, persistence, or CI.

## Analytic witness

The fixture defines:

- Curve A: `A(t) = (t, 0, 0)`, with `t ∈ [-1, 1]`.
- Curve B: a degree-one polyline with parameter domain `[0, 5]`, one unit interval per segment, through:
  `(0,-1) → (0,1) → (1,1) → (1,-1) → (0,-1) → (0,1)`.

These are explicit reference parameterizations for the analytic oracle. The test feeds the vertex lists to the legacy `Curve` input type; it does not claim that the current NODES API exposes these native parameter domains or returns these parameters.

There are three transverse event parameter pairs:

| A span | B span | Point | tA | tB |
| ---: | ---: | --- | ---: | ---: |
| 0 | 0 | (0, 0, 0) | 0 | 0.5 |
| 0 | 2 | (1, 0, 0) | 1 | 2.5 |
| 0 | 4 | (0, 0, 0) | 0 | 4.5 |

The first and third events are different events: B visits the same geometric line segment twice, at different parameters. The legacy point projection contains only the two unique positions `(0,0,0)` and `(1,0,0)`.

`tests/ccx_repeated_event_provenance_dec08.rs` runs this fixture through the current `nurbs_nodes::run(K::ExactCurveCurve, ...)` entry point. It verifies the reference parameter pairs against both piecewise-linear definitions, then asserts the two point-only results separately. The test intentionally characterizes information loss; it does not claim that the legacy output is a complete CCX event result.

## Source-level finding

At this baseline:

1. `kernel_bridge::curve_curve` returns `Vec<P3>`, not event records.
2. The solver refines candidate piece pairs, then merges results whose world positions are within `100 × tol::ABS`. The two origin visits therefore collapse before the node adapter receives them.
3. `nurbs_nodes::run` maps the returned points to `Value::Point`. It has no access to the discarded pair of piece parameters.
4. A subsequent `closest_parameter(point)` lookup cannot recover both preimages. At the origin in this fixture, the correct B parameters are both 0.5 and 4.5. One closest-parameter result cannot reconstruct the missing event.

This is a kernel event-provenance limitation, not a defect that can be repaired by reordering or reshaping the node's point list. Adding more independently evaluated parameter companion nodes would still leave the event count and correspondence incomplete.

## Contact, overlap, and multiple solutions

- **Distinct multiple hits:** the legacy point API can return multiple spatially distinct points. PR [#1239](https://github.com/07egta/NODES/pull/1239) already covers a two-hit polyline crossing. This new witness covers the different case where distinct parameter pairs share one world position.
- **Tangency/contact:** the current return type has no event-kind field. A point alone cannot distinguish a transverse crossing from a tangential contact. Parallel tangent directions are only a candidate diagnostic; at a kink or along a coincident interval they do not establish a unique contact classification. PR [#843](https://github.com/07egta/NODES/pull/843) owns numerical curve refinement and remains separate.
- **Positive-length overlap:** a list of isolated points cannot encode an overlap interval or the correspondence between its two endpoint parameter pairs. PR [#950](https://github.com/07egta/NODES/pull/950) proposes a node-local rejection for identical/reversed curves and degree-one collinear segment overlaps, but that does not classify general partial NURBS overlaps. This increment does not duplicate that guard or claim general overlap support.
- **Ordering:** the current point list follows candidate traversal with spatial deduplication; it is not a lossless, event-indexed tuple list. Sorting or independently evaluating point and parameter companions cannot restore the original correspondence.

The repeated-visit geometry is also listed as a pending analytic expectation in [#1450](https://github.com/07egta/NODES/pull/1450). This increment makes that one case executable against the current CCX entry point without modifying #1450's files.

## Correct boundary for a future complete contract

A complete implementation needs the solver to retain one record per event, at minimum:

`(point, tA, tB, eventKind, residual)`

A positive-length overlap needs a separate interval record with both endpoint correspondences; it must not be flattened into ordinary point events. The node/evaluator layer can then project all requested output lanes atomically from the same event records. This is future kernel/evaluator integration work, not implemented here.

No closest-point reconstruction, new intersection algorithm, NURBS basis change, B-rep change, or claim of Grasshopper runtime parity is introduced by this PR.

## Validation

Focused command:

```sh
cargo test --locked --test ccx_repeated_event_provenance_dec08
```

The repository's existing Check workflow runs formatting, all-target checks, strict Clippy, and all-target tests on Linux and Windows. Validate the exact PR head SHA; fixture authorship or an older PR's CI result is not evidence that this new test passed. No Rhino/Grasshopper runtime capture is claimed.
