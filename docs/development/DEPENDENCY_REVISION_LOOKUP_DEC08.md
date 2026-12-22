# Dependency revision scratch table (Dec 8)

Pinned base: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. Ordinary full-result evaluator only.
The published revision, exact-output comparison, eviction order/weight, graph validation,
level scheduling, cancellation and all PortId/PortRef and saved-format contracts are unchanged.

Previously each run built a separate BTreeSet of live node IDs and a BTreeMap of
published revisions. The original Dec 8 change unified them in `RevisionTable`;
current main keeps the table for dependency revisions only. Dense IDs use a bounded
vector indexed by checked conversion; high IDs use a BTreeMap, without allocating
up to the maximum serialized ID. Live unpublished/disabled IDs and absent IDs read
revision zero; cache entries for removed IDs are pruned separately by traversing
`graph.nodes` (ordered-key range/merge, with a BTreeSet fallback for empty or
reordered graphs), not from `RevisionTable` membership. Scratch is rebuilt per
evaluation.

For dense graphs this replaces ordered-tree revision lookups/inserts with O(1)
direct slot access. Sparse IDs retain ordered-map lookups and add up to V
Option<u64> slots, bounded by MAX_NODES. Full topology validation, per-node cache
checks, dependency edges and full output publication still run; no claim of
O(dirty) overall runtime or fewer kernel calls than the existing correct
incremental baseline.

## Reproduce

On each exact revision, use the same fixture (copy
`tests/dependency_revision_lookup_dec08.rs` into the pinned baseline checkout):
```sh
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --test dependency_revision_lookup_dec08 -- --nocapture --test-threads=1
cargo test --release --locked --test dependency_revision_lookup_dec08 -- --nocapture --test-threads=1
```

Run the release command at least five times on each revision on the same idle
machine; alternate revisions and report medians of cold, warm, local edit and
fresh edited graph times from the revision_table lines. The comparison excludes
fixture construction and assertions. No timing threshold in CI.
At 100 / 1,000 / 10,000 nodes, dense, sparse and mixed/reversed IDs, the required
counts are respectively 100/1000/10000 cold, 0 warm and 3 local edit, with all
other outputs cached. Assert each exact scalar independently and compare to
a fresh evaluator. Separate lifecycle regression exercises removed/reinserted
identical IDs, shrinking dense bounds, disabled nodes, rewiring and cancellation;
a small remote fixture covers the hidden source revision.

Independent seeded JS model: 1,000 randomized mixed-ID tables and 176922
membership/revision checks matched the previous separate set + published map
(including high IDs). This is an algorithm check, not a Rust test or timing result.
Local Cargo/Rust are unavailable; direct clone failed DNS. Actual Rust compilation,
formatting, test execution and runtime timings are unverified until CI/manual runs.

Related open work: #934 remote indexing/levels; #937 cache policy; #976 dispatch;
#1181 phase measurements; #1183 compensating edits; #1185 graph adjacency;
#838 demand planning; #1130 native port evaluator. No unmerged dependencies;
shared engine.rs hunks require integration review. Keep draft.
