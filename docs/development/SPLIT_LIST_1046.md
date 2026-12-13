# Split List (#1046): GH1 contract and regression fixtures

- [GH1 public component inventory](https://grasshopperdocs.com/components/grasshoppersets/splitList.html): generic list L, integer i, two separate generic outputs A (before i), B (from i).
- [GH1 SDK integer type](https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.types.gh-integer/): signed Int32. Index bounds are not the same as NODES' allocation limit (MAX_ITEMS).
- [Developer explanation, 2017](https://www.grasshopper3d.com/forum/topics/split-list-with-negative-index?overrideMobileRedirect=1) and [McNeel forum, 2019–2024](https://discourse.mcneel.com/t/wish-negative-index-input-for-split-list/92605): negative Split List indices are not tail-relative in GH1. NODES grouped API explicitly rejects them atomically, rather than wrapping or silently converting to zero. The exact GH diagnostic and branch-level error publication are unverified.

The existing data_tree::split_list partitions a borrowed slice at min(i, len).
Use it once for each matched branch, with distinct port IDs 1 (A) and 2 (B).
A nonnegative Int32 index above the branch length yields all of A and empty B;
this preserves existing NODES clamp behavior, now for the entire nonnegative
Int32 range. A split cannot grow the input by the index. Fractional, nonfinite,
wrong-type, missing, negative, and above-Int32 indices are errors in the grouped
API. GH implicit numeric casts and exact out-of-range warnings are not certified.

Independent expected values in tests/split_list_ports_1046.rs cover both legacy
kind aliases through the grouped API, empty input (including branchless tree),
singleton, zero, interior, exact length, oversized index, Int32 limits,
duplicates, mixed types, sparse paths, per-branch indices and atomic failure.
Empty matched paths are kept in both lanes. Matching (including scalar broadcast)
is the existing NODES policy; multiple index items in one branch still use
the first item, and exact GH multi-index expansion is not verified.

Scope: grouped Split List only; legacy single-output Head/Tail selectors,
Dispatch, Shift List, shared tree matching, graph registry, routing, and
persistence unchanged. The grouped API is not yet graph-routable on main.
No live GH1 execution or local Rust build; check the exact PR head's CI.
