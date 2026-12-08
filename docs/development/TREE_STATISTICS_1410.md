# Tree Statistics: bounded structural observation

This follow-up is stacked on #1465 and covers only the node-local
`tree_statistics_outputs` contract. It does not create another Tree Statistics
kernel, graph endpoint, evaluator path, or persistence representation.

## Output contract

- `branch_count` is the number of existing branch keys. It is the GH1
  Tree Statistics **Count (C)** meaning and includes explicit empty branches.
- `item_count` is the total number of item slots across all branches. This is
  NODES-only aggregate metadata; it is not an additional GH1 output port.
- `paths[i]` and `lengths[i]` describe the same source branch.
- Paths are emitted in the source `BTreeMap` lexicographic order. Sparse
  indices are not expanded into missing branches.
- An empty tree returns zero counts and empty arrays. A tree with one explicit
  empty branch returns one branch, zero items, that path, and a length of zero.
- Values are counted as slots. The implementation does not inspect, convert,
  deduplicate, reorder, or otherwise modify payload values.

The API returns `data_tree::Path` topology metadata. It does not invent a
runtime `Value::Path` type or claim ordinary graph-port routing.

## Bounds and implementation

The existing `data_tree::validate_topology` remains authoritative: paths have
1–32 indices, each index is at most `i32::MAX`, and branch/item/weight limits
are unchanged. The statistics pass preallocates its two output arrays, clones
each path once, derives each length and the aggregate item count in one pass,
and checks cancellation between branches. It avoids the intermediate
`Vec<(Path, usize)>` previously created by `data_tree::statistics`.

This change does not modify Data Tree storage, compression, matching,
evaluation, codecs, or save formats.

## Regression coverage

- Sparse, mixed-depth paths with indices near the accepted upper bound.
- Maximum supported branch count, a 32-index path, explicit empty branches,
  heterogeneous values, and separate branch/item totals.
- Lexicographic path order and exact path/length alignment.
- Branchless versus explicit-empty tree semantics.
- Invalid path depth and out-of-range path index.
- Mid-scan cancellation and source-tree immutability.

## Compatibility and verification limits

The P/L/C mapping is based on the public GH1 Tree Statistics component
description and the existing #1465 port-contract audit. No live Grasshopper
runtime was available to capture an executable oracle; therefore this is not
a claim of exact GH1 runtime parity for every edge case. Native Path value
support, graph routing, and ordinary-canvas multi-output integration remain
separate work.

The repository Check workflow runs on the PR merge candidate. The parent
#1465 Check currently stops at workspace formatting in its existing
`examples/coverage_inventory.rs`, before compilation; that file is outside
this follow-up. To keep this task independently testable without rewriting
the parent's files, `.github/workflows/tree-statistics-contract.yml` checks
the exact pushed head, formats only the changed Rust files, and runs the
focused contract test on Linux and Windows (plus focused Clippy on Linux).

The current authoring environment does not provide the Rust toolchain, so no
local `cargo fmt`, `cargo check`, Clippy, or Rust test result is claimed.
