# Evaluate Curve multi-output branch and atomic-failure audit

## Provenance and scope

- Base: #1611 head `131b7d8d569bde08fe6d10324004a5918c511cb2`; stacked on #1611 -> #1238 -> #1119, not directly on main.
- Main observed at task start: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.
- Fixture-only change in `tests/evaluate_curve_multi_branch_oracles.rs`. No Curve Frame, NURBS evaluator, curve kernel, shared graph/evaluator, port IDs or persistence changes.
- GH1 published component: [Evaluate Curve](https://grasshopperdocs.com/components/grasshoppercurve/evaluateCurve.html), C/t inputs, P/T/A outputs. Reparameterization is of the curve input, not an invented additional t input.

## Independent closed-form oracle

Quadratic nonrational Bezier on native [2,6], control points (0,0,0), (1/2,0,0), (1,1,0):

- `s=(t-2)/4` in native mode; `s=t` in normalized mode.
- `P=(s,s*s,0)`.
- `T=(1,2*s,0)/sqrt(1+4*s*s)`, a unit *directed* tangent, independent of parameter scale.
- `A=0` for a smooth polynomial interior and each open endpoint.
- The displayed preview geometry is intentionally false, preventing accidental use of preview polyline positions.
- Sparse parameter branch `{2;7}` at s=0,1/2,1 and empty branch `{9}` must appear identically and independently in all three output trees; IDs 4/5/6 and types remain unchanged.

The other test characterizes the current **atomic grouped failure**: an invalid third parameter after two valid values returns an error instead of partial P/T/A; constant-curve position is well-defined but its tangent is not, and the group must fail without a fabricated unit tangent. This is a current NODES policy rather than a claim that GH1 uses precisely the same missing-value contract. #1042/#1043 graph routing and per-port errors are out of scope.

## Non-overlap

#1238 already tests nonunit native domains, reparameterization, reversed trims, nonuniform corners, rational line/circle, stationary tangent and helix. #1611 tests finite extreme-magnitude tangent normalization and a tapered elliptic helix. #1119 tests simple branch matching, empty branches and kink angles. This fixture combines independent nonunit-domain analytic output expectations with sparse and empty branches, plus late error atomicity. No production code is reintroduced.

## Verification to collect against exact head

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --test evaluate_curve_multi_branch_oracles
cargo test --all-targets --locked
```

The repository's existing Check workflow is triggered by pull requests (Linux then Windows). No separate workflow is added, and no CI success, actual Rhino/GH run, or native local Rust execution is claimed until evidence is available. Keep Draft; do not merge main or enable auto-merge.
