# Mass Addition (numeric output contract)

Public references: [AppliCraft Maths component guide](https://www.applicraft.com/ghcp_maths/) describes Result (R) as the total and Partial Results (Pr) as the running totals; [McNeel's data-structure guide](https://developer.rhino3d.com/guides/grasshopper/gh-algorithms-and-data-structures/data-structures/) describes sums per branch.

Current NODES uses two existing nodes with independent primary outputs:
- `MassAddition` (合計): R, one Number per branch, including zero for an explicit empty branch.
- `MathMassAddition` (累積和): Pr, an ordered list of prefix sums, including an empty list for an explicit empty branch.

Connect the same numeric input tree to both. Their original IDs, input keys and primary output types remain unchanged. This is not a native two-output Grasshopper node. Adding named R/Pr endpoints would require routing work outside the current scope.

`tests/fixtures/mass_addition_outputs.json` contains independent analytic expectations, not Grasshopper runtime recordings. Exactly representable values and the rounded integer prefixes use absolute tolerance 0. The decimal case uses absolute tolerance 1e-15; no magnitude-scaled tolerance can hide a lost final 1. The empty-list contract is the existing NODES behavior, not a claim about GH's solver on missing or empty data. Non-numeric overloads and GH's exact rounding/empty-branch behavior require an actual GH oracle.

The current sequential prefix implementation loses small terms in [1e16, 1, -1e16] and its sign-reversed counterpart; the existing final aggregate retains them. These cases still exercise the actual total, path, and partial list length in the active tests. The dedicated analytic prefix test is explicitly ignored until #505 (exact cumulative accumulator) or its replacement is integrated. #1187 optimizes the same list arm; do not overwrite either implementation or its tests.

Run:
```sh
cargo test --locked --test mass_addition_output_contract
cargo test --locked --test mass_addition_output_contract -- --ignored
```
The second command is expected to fail on base `54b8034b38e25038460ccc14e0ae30952ddf6565`; after a numerical fix, remove the ignore and require it in regular CI. A passing regular CI run is not proof of complete Mass Addition parity.
