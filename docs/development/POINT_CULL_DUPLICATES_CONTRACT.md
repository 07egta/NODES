# Cull Duplicates / Create Set: public contract audit

Base: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`. Independent point-culling correction; no shared membership, mesh repair, geometry tolerance, type system, evaluator or port model changes.

## Public references

- [Grasshopper Docs: Cull Duplicates](https://grasshopperdocs.com/components/grasshoppervector/cullDuplicates.html): point list plus proximity distance; point, index and valence outputs.
- [McNeel forum: three modes](https://discourse.mcneel.com/t/cull-duplicates/69537): retain one, remove all or average.
- [Grasshopper Docs: Create Set](https://grasshopperdocs.com/components/grasshoppersets/createSet.html): generic list input; distinct values plus index mapping; no tolerance input.
- [IArchway: Leave One example](https://iarchway.com/en/cull_duplicates/): describes first occurrence retention. The public sources do not establish exact grouping of tolerance chains, all tie cases, or the zero/negative tolerance policy.

## Current NODES scope

| Contract | Status |
|---|---|
| PointCullDuplicates: first retained point, input order, Euclidean distance | Preserved existing greedy single-output contract; inclusive boundary is a NODES policy |
| Tiny positive tolerance / large coordinates | Avoid saturated grid coordinates and overflow; use hypot and subnormal normalization |
| CreateSet: exact numeric and point equality, first occurrence | Existing implementation; independent comparison fixture only |
| Strings, case sensitivity, culture, mixed textual/numeric comparison | Blocked: Value and DataType do not have a text variant |
| Cull Duplicates Average / Cull All, I/V; Create Set M | Not implemented here; require mode/port ownership coordination |
| GH exact default tolerance, chain grouping, ordering for every generic type | Not verified against a running Grasshopper instance |

The existing grid can saturate at i64 extrema for sufficiently small tolerance; adding neighbor offsets may panic in debug builds or wrap in release. Squared distance can also underflow even for distinct valid points. The local replacement keeps the existing grid approach with a bounded quotient and a conservative cell width; the actual acceptance distance is still the requested tolerance. For extreme mixed coordinate scales the widened buckets can be less selective (potential quadratic candidate comparisons); candidate scanning is cancellable. No performance claim.

Existing open PR #1006 owns CreateSet and the shared set index; its gh_gaps2 changes concern set algebra, not PointCullDuplicates. #1003 touches other list arms; #722 touches integer division and centroid. Do not overwrite or merge those PRs. #1119 owns standard multi-output integration. The public references are used to establish high-level contracts, not to reproduce third-party code or to claim exact GH parity. No new dependencies.

## Reproduce

```sh
cargo test --locked --test point_cull_duplicates_contract
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

The tests use the exported branch-level node entrypoints and literal expected results, not the implementation as the oracle. Local Rust/cargo/rustfmt and direct GitHub DNS unavailable; CI results must be recorded separately against the actual head SHA. No GH runtime or Windows GUI run.
