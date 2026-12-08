# Curve-Curve node audit

Date: 2026-12-08  
Audited base: `29305e2b9b9015ac1143966cab004438eed03623` (`main`)

## Scope and coordination

This audit exercises the existing `NodeKind::ExactCurveCurve` entry point through
`nurbs_nodes::run`. It does not implement a new intersection algorithm.

- Reuse the existing `kernel_bridge::curve_curve` implementation.
- Do not change `kernel_bridge.rs`, the NURBS/B-rep kernels, curve evaluation,
  BVH/acceleration, node IDs, graph evaluation, multi-port infrastructure,
  persistence, or dependencies.
- Keep this increment independent of the unmerged precision/intersection work
  in PR #843.
- PR #1239 already audits the broader CCX/CLX/PCX contract and changes
  `src/nurbs_nodes.rs`, `src/gh_curve_surface.rs`, and its own fixture/docs.
  This increment avoids those shared paths and adds a separate Curve-Curve
  characterization test plus this report.
- References #1405 (partial coverage; do not close).

## Current main implementation

The node takes two `Curve` inputs and maps the kernel's `Vec<P3>` to a list of
`Value::Point`. The current kernel path:

1. Extracts ordered rational Bézier pieces from each curve.
2. Samples each piece (`12 * degree` intervals for degree greater than one).
3. Uses closest points on sampled segment pairs to seed candidate parameters.
4. Refines each candidate on the original extracted pieces with a bounded
   Gauss-Newton iteration using numerical derivatives.
5. Accepts a refined pair only when its residual is at most
   `tol::ABS * 10`.
6. Deduplicates accepted results by world-space point distance
   `tol::ABS * 100`.

The final return type is `Vec<P3>`. The refined local parameters are discarded.
The node adapter therefore cannot provide the native-domain `tA` and `tB`,
event identity, contact classification, or overlap intervals. A closest-point
query after the fact is not a lossless inverse: a curve can visit the same
position at multiple parameters, and different native parameter domains must
be preserved.

## Independent fixtures and observed contract

The new integration target is
`tests/curve_curve_node_audit.rs`. Its fixtures are constructed from analytic
linear and quadratic NURBS/polyline geometry and exercise the actual existing
node entry point.

| Case | Independent expectation | Current point-only behavior |
|---|---|---|
| Asymmetric line crossing; A domain [2, 6], B domain [-4, 4] | P=(2,0,0), native tA=3, tB=2 | One correct point; neither parameter is returned |
| Reversed operand order | Same geometric crossing | One point in either operand order |
| Two transverse polyline crossings | P=(1,0,0), then P=(3,0,0), ordered along A | Two distinct points in A traversal order |
| Quadratic tangency y=(t-0.37)^2 against y=0 | One even-multiplicity contact at P=(0.37,0,0) | One point; no crossing/contact classification |
| Partial collinear overlap, A=[0,3], B=[1,2] | A t=[1/3,2/3], B t=[0,1] | One endpoint-like point only; no overlap interval or second endpoint |
| A visits the same position at tA=0.25 and 0.75; B at tB=0.5 | Two distinct parameter-pair events at the same P=(0,0,0) | One point after world-space deduplication; event multiplicity is lost |

The tangent and overlap rows are not assertions of complete geometric
intersection semantics. They characterize what the current point-only API
does and make the missing event information explicit. In particular, a
successful point result at a tangent does not classify it as tangent, and a
point returned for coincident geometry is not an overlap representation.

## Findings

- **Point accuracy:** the analytic transverse, multiple-hit and tangent fixtures
  exercise the existing candidate/refinement path and assert the expected
  positions.
- **Native parameters:** unavailable at the node boundary. The current kernel
  returns points only and does not preserve the original native parameter pair.
- **Tangency:** a simple quadratic tangent can produce its contact point, but
  the API does not distinguish even-multiplicity contact from transverse
  crossing.
- **Overlap:** partial collinear overlap is not represented as an interval.
- **Multiple solutions:** spatially distinct crossings remain separate and are
  emitted in A traversal order. Distinct parameter events at the same world
  point are merged by the final spatial deduplication.
- **Safe local action:** add independent node-entry characterization fixtures
  and document the existing contract. Do not synthesize parameters using
  closest-point projection or claim unsupported event semantics.

A future event-level contract requires an event-bearing kernel API that retains
both native parameter values and stable event identity through refinement,
and represents overlap intervals separately from isolated contacts. That work
is deliberately outside this node-layer audit.

## Verification

Local authoring environment has no `cargo`, `rustc`, or `rustfmt`; therefore
the new Rust tests have not been compiled or executed locally. No Rust pass or
runtime metric is claimed.

The repository's `.github/workflows/windows.yml` Check workflow runs:

- Linux: `cargo fmt --all -- --check`, `cargo check --all-targets --locked`,
  `cargo clippy --all-targets --locked -- -D warnings`,
  `cargo test --all-targets --locked`, and release builds.
- Windows: `cargo test --all-targets --locked` and release builds.

Require the exact PR head SHA to pass both Linux and Windows jobs before
considering this audit verified. Reproduce locally with:

```sh
cargo test --locked --test curve_curve_node_audit -- --nocapture
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

**Draft only. Do not merge.** No issue is closed by this audit.
