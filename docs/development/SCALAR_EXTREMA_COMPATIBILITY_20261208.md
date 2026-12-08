# Scalar extrema and Clamp compatibility audit

- Date: 2026-12-08
- Base: `29305e2b9b9015ac1143966cab004438eed03623` (`main`)
- Branch: `fix/scalar-extrema-clamp-bounds-20261208`
- State: active; initial audit saved before implementation
- Scope: scalar Min/Max, list Bounds, existing numeric comparison nodes, and Clamp only

## Initial findings

- `NodeKind::Min` and `NodeKind::Max` are two-input scalar nodes evaluated through `engine::num`. The shared `Value::number` contract rejects NaN and infinities before the IEEE min/max operations. Equal values and signed zero still need explicit compatibility fixtures.
- Legacy `NodeKind::Bounds` in `src/gh_nodes.rs` reduces an empty list from positive/negative infinity sentinels and then fails finite-output validation. `MathBounds` in `src/gh_maths.rs` already returns an empty result. The legacy node will be aligned with the no-output empty-list behavior and will use the first finite value as its reduction seed.
- Existing comparisons are `MathLargerOrEqual`, `MathSmallerOrEqual`, and `MathNotEqual`. They use the finite-number accessor and implement inclusive comparisons / exact inequality. Add explicit equal-value, signed-zero, and non-finite fixtures; do not invent new serialized node kinds.
- `Clamp` currently errors when its two numeric endpoints are reversed. The public Grasshopper component description defines Clamp as restricting a value between two numeric extremes, with a Domain input. NODES retains its existing three-scalar serialized port contract but will normalize endpoint order before clamping.
- Public component references do not define empty-list, NaN/Infinity, signed-zero, or reversed-domain edge behavior. These cases will be documented as explicit NODES safety/compatibility policies, not claimed as verified Rhino runtime behavior.

## Coordination and overlap review

Inspected actual changed-file lists and patches for open PRs #1187, #974, #871, #722, #1233, #1277, and #1281. Their relevant changes are in the Maths list-scan, batch dispatch, trig/vector, domain, and statistics hunks. This task avoids editing `src/gh_maths.rs`, the shared evaluator, Data Tree, Domain construction, statistics, and optimization/solver code. The existing test target `tests/aggregate_numeric_regressions.rs` is not in those PR diffs.

## Planned changes

1. Make legacy Bounds return no values for an empty list and reduce non-empty values without infinity sentinels.
2. Normalize reversed Clamp endpoints; retain equal-endpoint behavior and finite-input rejection.
3. Add Grasshopper public-component contract fixtures for Min/Max, Bounds, inclusive comparisons, and Clamp in the existing aggregate numeric regression suite.
4. Record exact public-spec limits, test cases, and verification status here.

## References

- Grasshopper component index: https://grasshopperdocs.com/completeIndex.html
- Clamp component: https://grasshopperdocs.com/components/grasshoppermaths/clamp.html
- Bounds description: https://www.applicraft.com/ghcp_maths/

## Validation status

- No local Rust toolchain is installed in the available container, so local `cargo` execution is unavailable.
- The repository's `Check` workflow runs fmt, check, strict Clippy, all-target tests, and Linux/Windows release builds. Final verification will be recorded against the exact PR head SHA after GitHub Actions completes.
- No dependency, serialized node ID, port key, Domain, statistics, solver, or CI workflow changes are planned.
