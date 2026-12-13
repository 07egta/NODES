# Scalar extrema and Clamp compatibility

- Date: 2026-12-08
- Base: `29305e2b9b9015ac1143966cab004438eed03623` (`main`)
- Implementation branch: `fix/scalar-extrema-clamp-bounds-20261208`
- Draft PR: https://github.com/07egta/NODES/pull/1537
- Status: implementation committed; exact-head CI pending

## Scope

Only scalar Min/Max, list Bounds, the existing numeric comparison nodes, and Clamp are covered. No changes to statistics, Domain construction, the optimization/evolution solver, shared evaluation, Data Tree matching, node IDs, port keys, saved formats, or dependencies.

## Findings and changes

| Area | Existing contract / finding | Result |
|---|---|---|
| Min / Max | Two scalar inputs; finite values are read through `Value::number`. Equal values are valid. Disconnected inputs retain the existing A=0 / B=10 defaults. | Selection now uses an explicit IEEE 754-2019 minimum/maximum helper, so `Min(-0.0, 0.0)` is `-0.0` and `Max(-0.0, 0.0)` is `+0.0` deterministically. Added graph-level defaults, equal-value, signed-zero, and non-finite regressions. `f64::MAX` is not reachable through the Number node or the Min/Max ports (both are bounded to ±1e6), so the graph-level opposite pair is ±1e6. |
| Bounds | Legacy `NodeKind::Bounds` generated (+∞, −∞) for an empty list and failed finite-output validation. `MathBounds` already returned no values. | Legacy Bounds now returns no values for an empty list, matching the existing MathBounds empty-output contract. Non-empty results remain [minimum, maximum], with the same deterministic signed-zero minimum/maximum for both Bounds nodes. |
| Comparisons | `MathLargerOrEqual`, `MathSmallerOrEqual`, and `MathNotEqual` use finite scalar access and direct IEEE comparisons. | Existing operators retained. Fixtures verify inclusive equality, exact inequality, signed zero, missing inputs, and rejection of NaN/±∞. |
| Clamp | Existing three-scalar NODES port contract was retained; reversed endpoints previously returned an error. | Endpoints are normalized to numeric low/high before clamping. Equal endpoints collapse to that single value. All three inputs remain finite-only. |

## Grasshopper public contract and limits

The Grasshopper component index describes Minimum and Maximum as returning the lesser/greater of two items, Bounds as creating a numeric domain encompassing a list, and Larger Than / Smaller Than as inclusive comparisons. The Clamp component page describes a Value input and a Domain input, returning the clamped value. NODES retains its pre-existing three-number Clamp ports (`x`, `min`, `max`) rather than changing serialized port keys or the Value model.

Public references do not define empty-list, NaN/Infinity, signed-zero, or reversed-domain edge behavior. Therefore:
- Empty Bounds returns no values; it does not fabricate an infinite or zero-width range.
- NaN and infinities are rejected by the shared finite-number conversion path.
- Reversed Clamp endpoints are normalized. This is a deterministic NODES policy based on the public description's “numeric extremes”, not a claim of observed Rhino runtime parity.
- Signed zero follows IEEE 754-2019 minimum/maximum (`-0.0` below `+0.0`) in Min, Max, Bounds and MathBounds. This is a deterministic NODES policy; it is not represented as a Grasshopper runtime oracle.

## Independent regression fixtures

The existing `tests/aggregate_numeric_regressions.rs` suite now includes `scalar_extrema_compatibility`:
- Min/Max: disconnected defaults, equal inputs, ±0 tie selection, the ±1e6 port extremes, and non-finite rejection.
- Bounds and MathBounds: empty, singleton, all-equal, reversed item order, signed zero, extreme finite values, and non-finite rejection.
- Comparisons: inclusive equal cases, inequality, signed zero, missing inputs, and NaN/±∞ rejection.
- Clamp: reversed endpoints in both directions, equal endpoints, missing input, and non-finite values in each input position.

## Coordination

Reviewed the actual changed-file lists and patches of open PRs #1187, #974, #871, #722, #1233, #1277, and #1281. The production changes are restricted to the legacy Bounds arm in `src/gh_nodes.rs` and Clamp spec/evaluation in `src/math_nodes.rs`. No edits were made to `src/gh_maths.rs`, `src/engine.rs`, `src/model.rs`, the statistics implementations, Domain implementations, or solver code. The test additions use the existing aggregate numeric regression file, which was not in those PR diffs.

## Verification

- Local Rust/Cargo execution: unavailable; the container has Git but no Rust toolchain, and cannot resolve github.com for a source checkout.
- Required verification: the exact PR head must pass the repository `Check` workflow on Linux and Windows (fmt, check, strict Clippy, all-target tests, release builds). Record the actual head SHA and job results in the PR before marking the work verified.
- No CI result from a different commit is evidence for this head.
