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
- PR #1239 already has independent active node-entry cases for transverse
  crossings, reversed operands, endpoints, disjoint curves, and two distinct
  hits. Its machine-readable fixture also records non-unit native domains and
  hand-derived parameter/overlap/tangent expectations. This PR reuses that
  coverage and avoids its changed files rather than duplicating those tests.
- This PR adds only three missing active characterization cases: quadratic
  tangency, partial collinear overlap (including reversed direction), and two
  parameter-pair events at one spatial position.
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
`tests/curve_curve_node_audit.rs`. Its three active tests use analytic
quadratic and linear NURBS/polyline geometry through the actual node entry
point.

| Case | Independent expectation | Current point-only behavior |
|---|---|---|
| Existing asymmetric crossing; A domain [2, 6], B domain [-4, 4] (PR #1239 fixture) | P=(2,0,0), native tA=3, tB=2 | One point; neither parameter is returned |
| Existing two transverse crossings (PR #1239 fixture) | P=(1,0,0), then P=(3,0,0), ordered along A | Two distinct points in A traversal order |
| Quadratic tangency y=(t-0.37)^2 against y=0 (this PR) | One even-multiplicity contact at P=(0.37,0,0), tA=tB=0.37 | One point; no crossing/contact classification |
| Partial collinear overlap, A=[0,3], B=[1,2] (this PR) | A t=[1/3,2/3], B t=[0,1] | One endpoint-like point only; no overlap interval or second endpoint |
| A visits the same position at tA=0.25 and 0.75; B at tB=0.5 (this PR) | Two distinct parameter-pair events at the same P=(0,0,0) | One point after world-space deduplication; event multiplicity is lost |

The first two rows are existing independent cases from PR #1239, not
reimplemented here. The three new tests characterize missing event semantics.
A successful point result at a tangent does not classify it as tangent, and a
point returned for overlapping geometry is not an overlap representation.

## Findings

- **Point accuracy:** existing transverse and multiple-hit fixtures are already
  present in PR #1239. This PR extends active node-entry coverage to a simple
  quadratic tangency and asserts its analytic contact point.
- **Native parameters:** unavailable at the node boundary. PR #1239 records
  hand-derived native-domain expectations (including tA=3 and tB=2), but the
  current kernel returns points only and does not preserve the original native
  parameter pair. The node cannot reconstruct event provenance afterwards.
- **Tangency:** a simple quadratic tangent can produce its contact point, but
  the API does not distinguish even-multiplicity contact from transverse
  crossing.
- **Overlap:** partial collinear overlap is not represented as an interval;
  reversing the second segment does not add the missing interval information.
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

## Follow-up: actual native knot clocks and output mapping (2026-12-08)

Audited main again at `54b8034b38e25038460ccc14e0ae30952ddf6565`.
The point-only API and node adapter remain unchanged. PR #1239's Check
run 47939194377 completed successfully on both Linux and Windows for its
head `a365f63987c80b13c9f931532863605f2f206b61`; that is not evidence
that this PR passes. This PR's earlier Check run 48021765427 failed at
rustfmt (one multiline vector); compilation and tests were skipped.
The reported rustfmt change is applied in this follow-up.

All five active tests now compare the node's point sequence directly with
the existing bridge result, including exact cardinality/order, separately
from independent analytic expectations. Two additional tests use actual
non-unit knot vectors rather than only recording hypothetical domains:

| World point | Native pair, first clock | Native pair, second clock |
|---|---|---|
| (1,0,0) | (3,23) | (102,36) |
| (3,0,0) | (7,21) | (110,32) |

A is degree-one with controls (0,-2,0), (2,2,0), (4,-2,0).
Its native spans are [2,4], [4,10] or [100,104], [104,116].
B travels from (4,0,0) to (0,0,0), with domain [20,24] or [30,38].
The independent analytic pairs are evaluated on both original NURBS.
Separately sorting the B lane would swap the associations. The current
bridge returns identical geometric points within tolerance under both
clocks, with no parameter payload. The single-hit/empty case checks
native line domains [2,10] and [-4,4]; the crossing x=1 has analytic
pair (4,-2), while x=5 is outside A's span.

These fixtures intentionally distinguish passing point conversion from
unimplemented P/tA/tB publication. Do not substitute zero, normalized
parameters, independent sorting, or nearest-point guesses. A future
shared event API must retain event identity and the actual native pair
before its spatial deduplication; multi-port routing is separately owned.
No production files, GH runtime capture, or kernel change is included.

**Draft only. Do not merge.** No issue is closed by this audit.

## Follow-up: tilted rational circle and finite line (2026-12-08)

Rechecked main `b6e148016e1a7a6c5827b76f21647addb8bc2685`. The audited
`src/nurbs_nodes.rs` and `src/kernel_bridge.rs` blobs are identical to the
original base. PR #1560 already covers a centered secant at a circle seam
and a tangent in its stacked parameter-companion tests; its Check failed
at formatting. This independent fixture uses neither case nor those
companion nodes. #1617 covers weighted degree-one knot clocks separately.

Circle center (10,20,30), radius sqrt(2), orthonormal plane axes (1,0,0)
and (0,0.6,0.8). The exact rational circle has four quarter spans on [0,1].
The chord runs from (8,20.6,30.8) to (12,20.6,30.8) with native domain
[2,10]. The independent point/parameter pairs are:

| Point | Circle native parameter | Line native parameter |
|---|---:|---:|
| (9,20.6,30.8) | 3/8 | 4 |
| (11,20.6,30.8) | 1/8 | 8 |

Both rational span midpoints and the line parameter fractions are verified
directly on the original geometry. The node/bridge mapping is checked in
both operand orders. The geometric set is sorted only for comparison to
the analytic oracle; the raw node order must still match the bridge.
The shorter in-plane segment x=[9.5,10.5] is entirely inside the circle and
must not produce intersections, even though its infinite supporting line
does. Translating the full chord by 0.25 along the plane normal gives a
second miss. Both misses are checked with reversed operands.

This is an additional active Rust regression, not a claim that the node
publishes parameters or that GH runtime ordering is known. The official
[Grasshopper 1 CCX documentation](https://www.rhino3d.com/docs/grasshopper/Intersect/Curve-Curve/)
defines P/tA/tB, while
[RhinoCommon IntersectionEvent](https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.intersect.intersectionevent/)
also represents overlap intervals. No general kernel change or invented
overlap outputs are included. Local Rust execution remains unavailable;
require a fresh exact-head Check, including Linux and Windows tests.
