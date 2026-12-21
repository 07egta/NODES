# Data Tree path/branch storage performance (2026-12-07)

## Scope and baseline

Main inspected: `f19b5ba7308be052fc06a8657c065667c6e0b027`.

- [#405](https://github.com/07egta/NODES/issues/405) is a Curve/Surface-node issue, not a storage issue.
- [#258](https://github.com/07egta/NODES/issues/258) is the closed Data Tree umbrella; [#401](https://github.com/07egta/NODES/issues/401) / [#687](https://github.com/07egta/NODES/pull/687) cover typed Path/Null.
- [#829](https://github.com/07egta/NODES/pull/829) changes matching and Flatten in the same source file, but not the Builder lookup or topology validator. Reconcile context when integrating; this work does not depend on that PR.
- [#865](https://github.com/07egta/NODES/pull/865) covers GH1 conformance and matching benchmarks. This benchmark measures storage, not matching.
- The repository's [Data Tree contract](../DATA_TREE_ENGINE.md) defines deterministic numeric lexicographic paths, explicit empty branches and distinct missing paths. Actual GH1/GH2 executable oracle comparison remains separate.

Do not change the public `Tree.branches: BTreeMap<Vec<u32>, Vec<Value>>`, the Path alias, the matching rules, individual operations, the graph/cache model, or serialization. The existing evaluator safety budget remains 16,384 branches/items and half the total logical weight budget; 100,000+ branch workloads here exercise the raw public map only.

## Changes

1. Builder: retain the borrowed mutable branch from a single search. Existing keys incur one traversal rather than two; missing keys incur the unsuccessful lookup and insertion rather than two unsuccessful lookups and insertion. No key allocation on hits. Check limits and logical weight before inserting a missing branch or extending an existing one. Duplicate paths still append in input order.
2. Topology validation: consolidate the three branch traversals (count, weight, path validation) into one. Capacity errors still take precedence over invalid paths, including when the invalid path sorts first. Over-capacity inputs can return earlier; some invalid oversized inputs can perform more payload-weight work than the old count-first implementation, so this should be benchmarked rather than assumed faster universally.
3. Path display: format indices directly into one String, avoiding a temporary vector and individual numeric strings. Long decimal indices may still grow the output buffer.

No new dependency, unsafe code, global index, or format migration.

## Candidate comparison

| Storage | Exact lookup | Incremental insertion | Ordered traversal | Main trade-off |
| --- | --- | --- | --- | --- |
| Current BTreeMap + borrowed lookup | O(log n) path comparisons | O(log n) | O(n) | Public compatible; no duplicate index |
| BTreeMap entry with Vec key | O(log n) | O(log n) | O(n) | One search but allocates temporary keys on repeated hits |
| BTreeMap with boxed slice key | O(log n) | O(log n) | O(n) | Smaller key header on common 64-bit targets, API break |
| HashMap with Vec key | Expected O(1) hash lookup | Expected O(1) | Requires sorting or maintaining another index | Extra bucket capacity; hashing reads path indices |
| Sorted Vec of entries | O(log n) binary search | O(n) for arbitrary incremental insert | O(n) | Compact contiguous storage; compare only bulk build here |

These are asymptotic descriptions, not measured wall times. Each path comparison or hash can cost O(depth). On typical 64-bit targets Vec has a 24-byte header and Box<[u32]> a 16-byte fat pointer; actual header sizes are printed by the benchmark. The 8-byte theoretical difference per key is not measured resident memory or a complete B-tree memory estimate. Since native results are not available, retain BTreeMap in production and do not introduce a persistent redundant index or break the public key representation.

## Reproduce native measurements

Build once to exclude compiler memory and compile time:

```sh
cargo build --locked --release --example data_tree_storage_benchmark
cargo test --locked --lib branch_storage_tests
cargo test --locked --example data_tree_storage_benchmark
cargo test --locked --test data_tree_tests --test data_tree_contracts
```

The executable measures five samples, reports medians for build, mixed hit/miss
lookup and ordered scan. All candidates validate every hit/miss, empty branch,
ordered checksum, and item sequence. The sorted candidate is a bulk-build
alternative (one construction per unique path); the other modes execute three
append passes. The first pass creates explicit empty branches and subsequent
passes append two values to two-thirds of paths. Path comparisons use long
shared prefixes; use depths 1, 4, 16 and 32, and both shuffled and ascending
insertions. Validation timing is bounded by MAX_ITEMS; path-string timing may
use all raw paths.

```sh
target/release/examples/data_tree_storage_benchmark all 16384 4 shuffled
target/release/examples/data_tree_storage_benchmark all 100000 4 shuffled
target/release/examples/data_tree_storage_benchmark all 100000 32 ascending
target/release/examples/data_tree_storage_benchmark all 200000 16 shuffled
```

Run each mode in a fresh process to measure peak RSS (Linux):

```sh
for mode in fixture old borrowed entry boxed hash sorted; do
    /usr/bin/time -v target/release/examples/data_tree_storage_benchmark "$mode" 100000 4 shuffled
done
```

The fixture-only mode gives a common reference for input paths, lookup misses,
order and process overhead. RSS includes these plus allocator state and
temporary sort allocations; do not equate RSS subtraction with exact allocated
bytes. Record compiler, CPU, OS, target, mode, path depth, layout and raw
results; compare repeated runs on the same machine. Use the Windows executable
with the same arguments for the target laptop and measure peak working set
separately.

## Evidence and limitations

An independent Python semantic model was run in the authoring container:
10,004 generated/boundary validation cases returned identical logical weight
or error class; 100,000 unique paths and 300,000 append requests produced
identical sorted branch maps in the modeled old/new algorithms. Logical map
operations for that workload: old 700,000, borrowed 400,000 (42.86% fewer).
These are modeled operation counts, **not native timing or memory results**.
On a hit the code reduces two lookups to one; on a miss it reduces three
map operations to two. This does not establish a corresponding latency gain.

Rust/Cargo are absent and direct GitHub DNS is unavailable in the authoring
container. The native Rust tests, timings, resident memory and actual GH
application comparisons have **not** been run here. The independent draft
requires normal Linux and Windows CI and a release-mode benchmark before
claiming any measured speedup or changing storage representations. No claim
that the graph evaluator accepts 100,000 branches is made.
