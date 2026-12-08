# Set algebra compatibility fixtures (2026-12-08)

## Scope

This fixture set covers only the five binary set-algebra operations:

- Set Union
- Set Intersection
- Set Difference
- Set Difference (S) / Symmetric Difference
- SubSet

It deliberately does not test or modify Create Set, Duplicate Detection, Member Index, or Cull Duplicates. Tests enter through the existing public list-node dispatchers: `math_nodes::run_list` for Union / Intersection / Difference and `gh_gaps2::run_list` for Symmetric Difference / SubSet.

## Public Grasshopper contract

The public Grasshopper component descriptions define the mathematical membership operation:

| Component | Publicly documented meaning |
| --- | --- |
| Set Union | Unique objects present in either A or B |
| Set Intersection | Unique objects present in both A and B |
| Set Difference | Objects present in A but not B |
| Set Difference (S) | Objects present in A or B, but not both |
| SubSet | True when every item in B is present in A |

References:

- [Set Union](https://grasshopperdocs.com/components/grasshoppersets/setUnion.html)
- [Set Intersection](https://grasshopperdocs.com/components/grasshoppersets/setIntersection.html)
- [Set Difference](https://grasshopperdocs.com/components/grasshoppersets/setDifference.html)
- [Set Difference (S)](https://grasshopperdocs.com/components/grasshoppersets/setDifferenceS.html)
- [SubSet](https://grasshopperdocs.com/components/grasshoppersets/subSet.html)

The public descriptions do not specify a stable output ordering or a numeric comparison tolerance. They also do not document a complete equality relation for every possible generic runtime value. Therefore the tests do not claim exact Rhino / Grasshopper runtime parity for those details.

A [McNeel forum discussion about Set Difference on points](https://discourse.mcneel.com/t/set-difference-component-tolerance/123185) reports that changing Rhino document tolerance did not change the result; the suggested workaround is to use CullPt with its explicit tolerance input before set comparison. This is community-reported behavior rather than a formal component specification, so it is treated as supporting evidence only. The NODES fixtures keep set equality explicit and do not silently inherit Rhino document tolerance.

## Explicit NODES fixture policy

The fixtures make NODES' observable behavior explicit rather than inferring undocumented Grasshopper behavior:

- Inputs are treated as mathematical sets for membership: repeated values do not multiply outputs or change the SubSet result.
- Union preserves first occurrence in A, then appends first occurrences from B that were not already emitted.
- Intersection and Difference preserve the first-occurrence order from A.
- Symmetric Difference emits A-only first occurrences followed by B-only first occurrences.
- SubSet checks B as the candidate subset of A as the superset. Its result is represented as numeric 1 / 0 because the current NODES value model has no Boolean value variant.
- Finite numbers use exact binary64 equality with no epsilon. Positive and negative zero compare equal; adjacent representable values remain distinct.
- Number and Point are different value variants and never match one another. Structural values are compared within their own variant using the existing structural equality path.
- Non-finite numeric values and non-finite point coordinates are rejected by strict set algebra.
- Empty-set identities are tested, including the vacuous truth that the empty B is a subset of any A.
- Existing graph output budgets remain in force.

These order and equality rules are a deterministic NODES contract, not a claim that Grasshopper uses the same ordering or tolerance. A Rhino / Grasshopper oracle run is still required before making stronger parity claims.

## Fixture coverage

The independent Rust fixture module covers:

1. Duplicate-heavy numeric inputs and stable result order across all five operations.
2. Exact scalar and point-coordinate equality, signed-zero normalization, adjacent-float distinction, and no implicit point tolerance.
3. Mixed Number / Point values to prevent cross-type collisions.
4. Empty A and B combinations and SubSet direction.
5. Rejection of NaN / infinity and preservation of the existing output budget.

Run the focused tests with:

```sh
cargo test --locked --lib set_ops::compat_tests
cargo fmt --all -- --check
```

No local Rhino / Grasshopper executable is available in this validation path; only the published component descriptions are used as the reference contract.
