# Data Tree storage scaling (bounded measurement)

Draft only; do not merge or enable auto-merge.

Starting main: `ce63f51c848f4d91eea199396165a292f2e11f2d`.
Production Tree layout, evaluator, cache, dependencies, and existing Check
workflow are unchanged.

## Scope and overlap

- #865: GH1 conformance and transform/matching benchmark. This example does
  not benchmark matching, Graft, Flatten, or transpose.
- #982: cross-domain product performance and Windows/Linux comparison.
  This example isolates storage variables and records allocation bytes per
  operation rather than a whole-process peak for a mixed workload.
- #972, #1189, #1752, #1529: production optimization proposals; no code from
  these unmerged PRs is used. #1751 is Graft depth/limits, excluded.
- Main's examples/coverage_perf.rs uses a single rectangular transform fixture;
  it is not modified.

## Independent variables

Paths are fixed depth 2, unique `{7;b}`, ascending; values are finite
consecutive numbers. Distribute the requested **total** items across branches:
each gets floor(items / branches), with one extra in the first remainder
branches. Explicit empty branches stay present.

| Sweep | Branches | Total items |
| --- | --- | --- |
| Branch-count effect | 1, 16, 256, 4096, 16384 | 16384 |
| Total-item effect | 256 | 0, 64, 1024, 4096, 16384 |
| Edge cases | 0 / 1 / 16384 | 0 / 0 / 1 |

The overlapping (256,16384) case runs once: 12 distinct cases. MAX_ITEMS
is 16384 for both branches and total items; MAX_TOTAL_WEIGHT is 3000000
and the validated limit is half. For these paths and numeric payloads,
logical weight is exactly 3 * branches + items, not bytes. Maximum fixture
weight is 65536. No over-limit allocations or attempts to exhaust memory.

## Operations and measurements

1. Construct via the existing public Tree and validate topology.
2. Branch lookup, fixed 4096 queries with present and missing paths.
3. Item lookup, same precomputed query batch with out-of-range indices too.
4. Tree::clone (existing derived Clone).
5. apply_transform(None), which includes validation and clone.
6. reverse, which validates, clones and reverses each branch.

Single-threaded standalone release executable. One warmup per operation
and 21 measured repetitions; outputs dropped between repetitions.
Build includes validation, lookup includes checksum accumulation. Query
creation and complete correctness checks are outside timed intervals.
Each lookup query is compared with its analytic expected result; each
returned tree is checked for all paths, lengths, and numeric bit patterns.
The original tree is checked again after copying/reversing. Lookup batch
times must be divided by 4096 for an approximate per-query value; the
mixture of hit/miss queries varies with actual nonempty branches.

The benchmark-only allocator forwards requests to System and tracks actual
requested allocation sizes with atomics. Retained bytes are the increase
in live requested bytes before dropping the output; peak is the maximum
increment over that operation's starting live bytes. The input and
precomputed queries are resident but not included in the incremental
clone/lookup measurements. Their construction is outside those intervals.
The inherited realloc path counts the old and new blocks during copy.
Allocator bookkeeping, allocator overhead, executable/stack memory,
OS working set/RSS, geometry allocations and other processes are **not**
covered by these metrics. Timings include counter overhead and are not
un-instrumented product latency. A zero lookup peak means no Rust allocator
request in that interval, not zero process memory.

At most one input and one result tree are live for each operation.
After each repetition the counter must return to its baseline, and
incremental peak must be <= 64 MiB. This is a measured assertion after
the operation, not an OS hard memory quota; fixed scalar cardinalities
and no unbounded input also constrain allocation beforehand. No claim
of physical memory use on an arbitrary 16 GB system is made. The workload
is deliberately small relative to 16 GB; release compilation itself may
need substantially more memory than the executable.

## Reproduction

Run on the exact PR head in a clean checkout with the same Cargo.lock.

```sh
git rev-parse HEAD
rustc --version --verbose
cargo --version
cargo test --locked --example data_tree_storage_scaling
cargo run --release --locked --example data_tree_storage_scaling > samples.csv
```

Record CPU, OS, installed RAM, compiler, profile, fixture and lock hashes.
For OS-level process memory on Linux optionally build first, then execute
`/usr/bin/time -v target/release/examples/data_tree_storage_scaling` (whole
run peak RSS, not per-operation allocation). Windows Task Manager / process
working-set tooling is a separate corroboration. Do not compare those
numbers directly with requested allocation bytes.

CSV contains exactly 72 rows (12 x 6), each with p50, nearest-rank p95,
max time in ns, max retained and peak bytes, and 21 raw
`ns:retained:peak` triples separated by semicolons. CPU noise and allocation
instrumentation limit cross-machine comparisons; no hard timing pass/fail
threshold is imposed. Missing rows, failed assertions, or failed commands
must not be reported as successful measurements.

The path-filtered Windows workflow checks out the PR **head** SHA explicitly,
records the actual environment and uploads the CSV and metadata on success.
Existing Check may instead test GitHub's synthetic merge commit, which is
not interchangeable with an exact-head benchmark. The workflow is separate
from the shared Check workflow; no automatic merge or release.

## Evidence at authoring

| Evidence | Status |
| --- | --- |
| Source inspection at starting main | complete |
| Local Rust build / fmt / clippy / execution | not run: environment has no Rust toolchain; git clone DNS unavailable |
| Timing / retained / peak values | not measured yet; no estimated values reported as measurements |
| Windows CI | inspect PR's exact head Actions run and downloaded samples.csv |
| 16 GB physical Windows machine | not tested |

Starting main push Check run
[48285624337](https://github.com/07egta/NODES/actions/runs/48285624337)
was pending at inspection. The push auto-merge workflow
[48285624381](https://github.com/07egta/NODES/actions/runs/48285624381)
was cancelled. These are not candidate verification. Record the current
candidate run and conclusion in the PR body/comments without changing the
benchmark source SHA merely to update evidence. No data are inferred
from an old successful SHA.
