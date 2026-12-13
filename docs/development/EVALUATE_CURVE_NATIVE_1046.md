# Evaluate Curve: native-domain compatibility (#1046)

Stacked on the existing grouped-output draft #1119, at `eaf6eb3ec2c86168b9723c85e55d352d0910a7ac`.
Inspected main `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`.
This increment changes only the CurveEvaluate node-local adapter and its tests;
no curve evaluation algorithm, node registry, graph/evaluator, persistence or UI changes.

## Public contract

[GH1 Evaluate Curve](https://grasshopperdocs.com/components/grasshoppercurve/evaluateCurve.html)
lists C (Curve), t (Number in the curve domain), then P (Point), T (Vector),
A (incoming/outgoing tangent angle in radians).
[McNeel forum: parameter range](https://discourse.mcneel.com/t/parameter-range-for-evaluatecurve-curvature-components/51407)
describes reparameterizing the C input to the unit interval rather than assuming
that every native domain is 0–1. This is public documentation, not a GH executable oracle.

- `solve_evaluate_curve(..., CurveParameterSpace::Native, ...)` uses the active
  oriented native domain. `Normalized` selects [0,1] without changing shape,
  corresponding to the reparameterized curve input. No extra GH input is invented.
  The existing generic `solve` and legacy scalar node retain normalized semantics.
- P/T/A are independent trees, stable IDs 4/5/6, with existing matching and
  resource bounds. T is a unit vector stored in NODES' existing Point tuple
  type (a distinct Vector type is not yet available). Native NURBS queries use
  exact native knots and the existing one-sided derivative jet; no intermediate
  conversion to [0,1] can move a native corner to the wrong side.
- Outgoing tangent at an interior corner, inward tangent at endpoints,
  zero angle at an open endpoint, and both directed tangents at a closed seam.
  These are explicit NODES policies, not verified GH runtime edge conventions.
  Reject nonfinite/out-of-domain parameters, do not extrapolate or wrap.
  [ETH Zurich's GH teaching material](https://gramaziokohler.arch.ethz.ch/teaching-materials/03_grasshopper/4_nurbs/)
  documents a Grasshopper out-of-domain warning; its exact output values are
  unverified here. Strict rejection is a NODES policy, not certified GH parity.
- Stationary/undefined tangent returns the existing atomic grouped error,
  never an invented vector or angle. Per-output error publication and ordinary
  graph routing remain #1042/#1043 integration work. No native Vector claim.
  Native domains of analytic non-NURBS curves use their existing normalized
  evaluator after affine conversion; kernel precision limits are unchanged.

## Independent expectations

Nine integration tests in `tests/evaluate_curve_native_1046.rs`: quadratic
Bezier analytical position and unit derivative on [2,6], explicit normalization
and actual unit-domain remapping; reversed trimmed parabola; nonuniform exact
knot and inward trim endpoint directions; periodic quadratic B-spline midpoint
and tangent identities including both seam endpoints; invalid input, cancellation
and stationary tangent; an independently calculated nonuniform rational line
with native, normalized and reversed traversal; a constant curve and a
stationary endpoint (including reversed traversal); rational quarter circle on
[10,14] and a reversed trimmed analytic helix evaluated in both parameter spaces.
Existing #1119 tests cover open and closed polygon
angles, empty branches, and Shortest/Longest/Cross lane matching.

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --test evaluate_curve_native_1046 --locked
cargo test --test standard_outputs_1046 --locked
```

Local Rust toolchain and direct checkout are unavailable. Require exact-head
Check, including formatting, strict Clippy and native tests, before merge.
No Rhino/Grasshopper execution or production graph integration is claimed.

## CI follow-up

Check run 47939148355 stopped at rustfmt for the previous head
`ec6d7d8bfb483e4d8eed34d0d69f48b68bb51cf6`. Applied the reported two
formatting corrections in the scoped files; the other two formatting fixes
are already in the parent #1119. The new exact-head CI must still complete.

## Parent synchronization and additional analytic fixtures

Integrated the parent draft's two test-only commits at
`c85cf7bafb20256b160f033b166224b285407097` without changing the parent
branch or its production files. Preserved the parallel follow-up at
`150b687a9c326e8adc998c578fa6c32f92a64057`. The rational quarter circle
and non-NURBS helix fixtures use closed-form positions and directed tangents.
[AppliCraft](https://www.applicraft.com/ghcp_curve/) documents zero angles
at smooth locations and open endpoints. The exact native test and CI
outcomes remain pending; the runtime does not have cargo or a GH installation.
