# Scalar rounding and quantization contract

Base: `29305e2b9b9015ac1143966cab004438eed03623`

## Scope

This change is limited to the existing scalar `Round`, `Floor`, and `Ceiling` operations plus two appended scalar node kinds: `Truncate` and `RoundToMultiple`. The existing `MathTruncate` remains the list-statistics operation that removes symmetric extremes; it is not repurposed. No generic type-conversion, unit system, evaluator, or persistence format structure is changed; the new node identities are append-only.

## Public Grasshopper references

- GH1 Round is documented with `Nearest`, `Floor`, and `Ceiling` outputs: <https://grasshopperdocs.com/components/grasshoppermaths/round.html>.
- GH2 `Arithmetic.Unary.Truncate` is described as removing the fractional portion: <https://developer.rhino3d.com/api/gh2/type/grasshopper2.arithmetic.unary/>.
- The GH2 public component catalogue lists `Round To Multiple` under Maths / Operator: <https://www.rhino3d.com/docs/grasshopper2/specs/>.

The GH2 catalogue confirms the component name but does not publish its full numeric edge-case contract. This implementation therefore makes its chosen rule explicit below. No Rhino/Grasshopper runtime was available for direct differential execution; this is a public-spec and independent arithmetic contract, not a claim of measured GH runtime identity.

## Defined behavior

| Node | Rule | Midpoint |
|---|---|---|
| `Round` | nearest integer | away from zero |
| `Floor` | greatest integer less than or equal to x | not applicable |
| `Ceiling` | least integer greater than or equal to x | not applicable |
| `Truncate` | remove fractional part, toward zero | not applicable |
| `RoundToMultiple` | nearest integer multiple of positive step | away from zero |

- Negative values are handled by the same directional definitions; truncating `-2.75` yields `-2`, while floor yields `-3`.
- The scalar result remains binary64 `Number`; it is not silently cast to an integer storage type.
- NaN and infinities are rejected by the scalar result/input contract.
- `RoundToMultiple` requires a positive finite step. Zero, negative, NaN, and infinite steps are errors.
- No decimal epsilon is added. The inputs are the exact binary64 values supplied by the graph, not ideal decimal literals.
- The quotient is only a seed. Exact dyadic integer comparisons correct the candidate floor and compare the exact midpoint without relying on a rounded division. The final multiple is rounded once by binary64 multiplication.
- If the quotient cannot distinguish individual integer multiples at binary64 precision (at or above 2^53), the nearest exact multiple rounds back to the original input, so the input is retained. If the selected multiple overflows binary64, evaluation returns an error rather than publishing infinity.

## Fixtures

`tests/math_rounding_contract.rs` covers positive and negative ties, values immediately around half boundaries, signed zero, large integral floats, subnormal steps, decimal binary64 behavior, invalid steps, overflow, graph evaluation, and project save/reload. `tests/math_nodes_tests.rs` updates the registered scalar math spec count from 90 to 92 for the two appended nodes. A separate JavaScript model of the exact dyadic algorithm matched an independent BigInt rational oracle on 50,000 generated positive finite input/step pairs; this is not a Rust execution or Rhino runtime comparison.

## Coordination

Open PR #1277 (`f693ba0253b07ea05e31724d1af936466838e89e`, based on `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`) appends `Quartiles` and `Percentile` at the same `NodeKind` enum/`NodeKind::all()` tail and changes the same spec-count assertion. This branch is independent and based on current main. If both are integrated, retain all four variants, append them in a single enum/list tail, and reconcile the count to 94. PR #1277's `math_nodes.rs` spec/list changes are separate from this branch's scalar rounding dispatch and top-of-file spec hunks. PR #871 changes angle/vector hunks in `math_nodes.rs`; PR #974 changes the batch/vector path; PR #1281 changes variance code. PR #722 adds modulo regressions at the end of `tests/math_nodes_tests.rs`; its hunk is separate from the count assertion here. Those production hunks are not modified here.
