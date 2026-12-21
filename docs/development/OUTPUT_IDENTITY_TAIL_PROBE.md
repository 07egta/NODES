# Output identity: bounded tail rejection
Pinned base: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.

## Scope
The original evaluator already uses Arc::ptr_eq for immutable geometry, including
Mesh, and bitwise comparisons for Number and Point. Tree owns mutable public
BTreeMap/Vec collections. A cached pointer or content hash cannot establish
equality for them without a representation/invalidation contract; do not add
one here. No cache key, revision policy, scheduler, named-port contract, public
model, or dependency graph changes.

The proposed comparator changes only order: compare a long list's last value
first; for a multi-branch tree, probe the final path, item count, and final
value. Matching probes are not proof of equality: the original exact checks
still run. The threshold of 64 is a conservative initial choice, not tuned.
No deep geometry comparison or unsafe code is introduced.

## Analytical comparison counts (value comparisons, not measured latency)
| Workload | Baseline | Proposed |
| --- | ---: | ---: |
| One branch, 16,384 numbers, last value changed | 16,384 | 1 |
| One branch, 16,384 numbers, equal | 16,384 | 16,384 |
| One branch, 16,384 numbers, first value changed | 1 | 2 |
| 128 branches x 128 numbers, final value changed | 16,384 | 1 |
| 128 branches x 128 numbers, last path changed | 16,256 | 0 |
| 128 branches x 128 numbers, equal | 16,384 | 16,385 |
| Shared single huge mesh | 1 identity check | 1 identity check |

The multi-branch probe repeats at most one final value comparison on equal
trees. Head changes can pay one extra probe per level; no universal speedup is
claimed. The unchanged-list scan remains linear because the current
representation has no immutable shared list/branch identity.

## Reproduce
```sh
cargo fmt --all -- --check
cargo test --locked --lib output_identity_tests
cargo test --release --locked --lib output_identity_benchmark -- --ignored --nocapture --test-threads=1
```
The opt-in benchmark calls the pinned original comparator and candidate on
identical inputs, alternates order, uses black_box, and emits five trials with
nanoseconds per call. Compare medians by case; do not enforce a wall-clock
threshold on shared CI. Normal tests check bit patterns, shape allocation and
copy-on-write, Data Tree topology, head/middle/tail edits, and an actual named
Dispatch with a tail edit restricted to B and independent downstream caches.
Compare results with a fresh evaluator.

No Rust compiler or checkout network in the authoring environment: no native
measurements or local compilation are claimed. Record actual Check workflow
status for the candidate head separately in the PR. The existing opt-in
engine-perf workflow skips Draft PRs.

## Coordination
Reviewed open PR changed paths and engine hunks #934 (remote/levels), #937
(cache eviction/budget, adjacent engine context), #976 (scheduler), #1130
(native typed evaluator), #1165 (multi-port reference), #1181 (measurement),
#1183/#1184 (incremental/cache tests), #829/#972/#1189 (data-tree transforms),
#1594/#1601/#1603/#1676/#1682 (routing fixtures). No reliance on their
unmerged changes; shared file context will need integration review. Search is
not an exhaustive simultaneous PR audit.
