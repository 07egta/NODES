# Sets: list operation compatibility and performance

Scope: List Item, List Length, Reverse List, numeric Sort List, Cull Pattern,
Shift List, Sub List, Cull Index, Replace Items, Insert Items, keyed Sort List
and the existing Split List head/tail adapters. No common Data Tree,
registration, set algebra, combination or matching-engine changes.

Base: `f19b5ba7308be052fc06a8657c065667c6e0b027`. #405 is actually a curve/surface issue;
#717 integrates prior list fixes, #506 fixes nonzero Dispatch, #525 concerns
Truncate, and #829 is a separate Data Tree matching optimization.

## Public component comparison (GH1)

The following describes independently implemented behavior based on public
component descriptions, not a run against the proprietary Grasshopper engine.

| Component | Public interface / behavior | NODES contract and remaining differences |
|---|---|---|
| List Item | Zero-based index, optional wrap | Multiple indices in request order, negative wrap via Euclidean remainder, invalid unwrapped index errors; an empty base produces no items. |
| List Length | Count elements | Count per branch, empty branch returns zero. |
| Reverse List | Reverse item order | Generic values, unchanged type and payload. |
| Cull Pattern | Repeating Boolean mask | Finite nonzero = true (keep); empty pattern yields empty output. |
| Cull Index | Indices with optional wrap | Duplicate indices remove once; original order retained; out-of-range unwrapped indices error. |
| Insert Items | Items, indices, optional wrap | Existing original-list gaps 0..=length, same-gap input order, repeat last payload; new optional wrap cycles over length+1 gaps (NODES choice; exact GH insertion boundary semantics unverified). |
| Replace Items | Items, indices, optional wrap | Existing last edit wins; repeat last payload; wrapped negative indices work; missing payload errors rather than inserting Null. |
| Shift List | Integer offset and wrap | Positive left, negative right; nonwrapped truncation; modulo length when wrapped. |
| Split List | Two outputs at a split index | Existing independent Head/Tail nodes, split at index, saturate beyond length; no new multiport registration. |
| Sub List | Index domain, wrap; values and indices outputs | Retain start/count and value-only output to preserve saved projects; new optional wrap (off by default), negative start wraps; no GH domain/index output parity. |
| Sort List | Numeric keys with associated values | Numeric sort and separate keyed sort; equal finite keys retain original order, including signed zero; keyed list lengths must agree. |

GH has Null support that NODES does not implement here. Multi-branch and
scalar-settings matching still use existing NODES policies. Exact behavior
for duplicate insertions, invalid indices, nulls and settings lists has not
been certified by a live GH1 comparison.

References:
- https://grasshopperdocs.com/components/grasshoppersets/listItem.html
- https://grasshopperdocs.com/components/grasshoppersets/cullPattern.html
- https://grasshopperdocs.com/components/grasshoppersets/cullIndex.html
- https://grasshopperdocs.com/components/grasshoppersets/insertItems.html
- https://grasshopperdocs.com/components/grasshoppersets/replaceItems.html
- https://grasshopperdocs.com/components/grasshoppersets/shiftList.html
- https://grasshopperdocs.com/components/grasshoppersets/splitList.html
- https://grasshopperdocs.com/components/grasshoppersets/subList.html
- https://grasshopperdocs.com/addons/grasshopper-sets.html

## Complexity and measurements

Let n be base length, m be edit count, p be pattern length.

- Cull Index: O(n+m) time and n-byte mask, replacing ordered-set lookup
  for each item (O((n+m) log m)); duplicate removals do not double-count.
- Insert: O(m log m+n) worst case (O(m+n) for already sorted edits);
  flat (gap, original ordinal) array and sequential merge rather than
  one map/vector allocation per distinct gap. Same-position order is explicit.
- Replace: O(n+m), dense last-edit ordinal table (extra O(n) memory);
  each resulting payload is cloned once even when a position is edited repeatedly.
- Cull Pattern: O(n+p), exact output capacity and all-true/all-false paths.
- Keyed Sort: O(n log n) worst case, compact key/ordinal array,
  no stable-sort scratch required; sorted input skips sorting.
- Cancellation checked during linear scans; standard-library sorts
  are checked before and after, not interrupted mid-sort.

Run regular tests and existing integration tests:
```sh
cargo test --lib gh_nodes::list_ops::tests
cargo test --test data_tree_contracts --test data_tree_tests --test grasshopper_coverage
cargo test --release --lib gh_nodes::list_ops::tests::million_item_kernels -- --ignored --nocapture
```

The ignored release test uses 1,000,000 base items and compares outputs
and elapsed times for old tree-based cull/insert versus the actual new
kernels. It also exercises select, pattern, reverse, shift, subset, numeric
sort, keyed sort and replace at that scale. Measurements are observations,
not timing thresholds or a claimed speedup. The existing graph-wide
MAX_ITEMS=16,384 and weight budget are unchanged; a million-item graph
is **not** supported by this PR. Local Rust/CI execution was unavailable
at authoring time; actual timings and full validation remain pending.
