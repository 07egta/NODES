# Grasshopper Sets compatibility — targeted 2026-12-06 improvement

Baseline: `main` at `adc79d41f6276aca7be2c43c35664fc19396f551`. This is a **feature inventory, not an independently certified GH1 oracle**. Reference: [Grasshopper Sets component catalog](https://grasshopperdocs.com/addons/grasshopper-sets.html). GH1 behavior must be checked in Rhino for any undocumented defaults and output ordering.

| GH1 component | NODES implementation | Inputs/defaults | Outputs | Limitations / compatibility |
| --- | --- | --- | --- | --- |
| List Item | `ListItem` | list, index=0, wrap=1 | items | Out-of-bounds without wrap is error; no native Null |
| List Length | `ListLength` | list | count | Branch-list adapter |
| Reverse List | `ReverseList` | list | reordered list | Branch-list adapter |
| Sort List | `SortList` | numeric list | ascending list | Number-only |
| Shift List | `ShiftList` | list, offset=1, wrap=1 | reordered list | Exact GH shift direction unverified |
| Sub List | `SubList` | list, start=0, count=3 | sliced list | Range-domain input not modeled |
| Split List | `SetSplitHead`, `SetSplitTail` | list, split index | head/tail separately | Two nodes instead of two outputs |
| Insert / Replace Items | `InsertItems`, `ReplaceItems` | list, indices, values | list | Indexed operations; GH edge policies unverified |
| Member Index | `MemberIndex` | list, targets | matching indices | Multi-target indices flattened in one output |
| Weave / Dispatch / Sift | `SetWeave`, `SetDispatch`, `SetSift` | pattern + lists (Dispatch/Sift additionally side index=0) | selected list | Limited native multi-output, no Null |
| Shortest / Longest / Cross Reference | `SetMatchLength`, `SetCrossA`, `SetCrossB` | lists, mode 0=longest 1=shortest | list | Side-specific output and capped Cartesian expansion |
| Create Set | `CreateSet` | list | unique set | Comparison limited by NODES types |
| Union / Intersection / Difference | `SetUnion`, `SetIntersection`, `SetDifference` | two sets | set | GH ordering and tolerances unverified |
| Symmetric Difference / Subset / Disjoint | `SetSymmetricDifference`, `SetIsSubset`, `SetDisjoint` | sets | set / numeric truth | No dedicated Boolean value |
| Delete Consecutive | `SetDeleteConsecutive` | list, wrap=0 | distinct consecutive items | Numbers and points only |
| Find Similar Member | `SetClosestMember`, `SetClosestIndex` | candidate list, targets | values / indices separately | Numbers and points only |
| Replace Members | `SetReplaceMembers` | source, find, replace | changed list | Exact equality, numbers and points |
| Set Majority | **`SetMajority` (new)** | A, B, C (list access, no scalar defaults) | first-occurrence-order distinct values present in ≥2 sources | Numbers and points; exact equality; GH ordering not independently verified |
| Range / Series / Fibonacci | `GhRange` / `Series` / `SetFibonacci` | numeric inputs | numeric sequences | Defaults require per-component GH verification |
| Random / Jitter / Repeat / Stack | `Random` / `Jitter` / `RepeatData` / `SetStack` | per-node inputs | list | PRNG/seed parity not certified |
| Partition List | `PartitionList` | list, size | partitioned tree | Branch topology requires GH oracle |
| Null Item / Replace Nulls | **Blocked** | Null-capable values | unknown | NODES has no native Null variant |
| Text subcategory | **Out of scope** | text | text | NODES Value has no native text variant |
| Cartesian Product / Key-Value Search | **Missing / not assessed** | varied | varied | Need GH behavior and multi-output contract |
| Path / Branch / Flatten / Graft / Path Mapper | **Excluded from this PR** | — | — | Owned by Data Tree workstream |

## What changed

- Added a stable append-only serialized `SetMajority` node with O(N log N) membership construction, unique votes per source, first-seen order, signed-zero normalization, cancellation, and MAX_ITEMS limit.
- Added focused unit cases covering duplicates, empty inputs, points mixed with numbers, invalid NaN, and Cartesian cancellation.
- Added cancellation points to `SetCrossA` / `SetCrossB`; output size and traversal order are unchanged.
- Kept Data Tree API, graph matching, multi-output engine, persistence code, and unrelated node implementations untouched.

## Evidence / outstanding checks

- Unit tests are authored in `src/gh_sets.rs`; **local cargo test/fmt/clippy could not be run** (no network checkout available). CI results must be checked on the final PR SHA.
- GH1 exact ordering, default values, Null behavior and full 89-component parity are **not certified**.
- PR #525 (trim odd lists) and #505 (mass addition), plus #829 (data-tree), are deliberately not reimplemented.
- Issue #405 concerns Curve/Surface components, not Sets; this PR does not claim to close it.
