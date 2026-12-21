# Scalar Data Tree cardinality benchmark

## Scope and baseline

Started from main `ce63f51c848f4d91eea199396165a292f2e11f2d`. Existing drafts [#865](https://github.com/07egta/NODES/pull/865) (GH1 transforms/matching timings), [#1529](https://github.com/07egta/NODES/pull/1529) (production borrow/scratch changes and paired memory tests), [#972](https://github.com/07egta/NODES/pull/972) (path allocations/lookup), [#1752](https://github.com/07egta/NODES/pull/1752) (owned Flatten), [#1971](https://github.com/07egta/NODES/pull/1971) and [#1975](https://github.com/07egta/NODES/pull/1975) (empty-branch contracts) were identified. This is a measurement-only baseline on existing public APIs, not a replacement for their conformance or optimization work. No production source, manifest, lockfile, evaluator, serialization or shared workflow is modified.

## Matrix and bounds

Independent full factorial: branch count 1, 64, 1,024, 4,096; **total** scalar item count 0, 256, 4,096, 8,192. Every path has depth two; integer-valued f64 scalars are deterministic, with remainder distributed to the earliest branches. This intentionally includes empty branches when branches > total. Item hit is omitted at total=0 (not a zero-duration sample). Compare rows at fixed total or fixed branches, not just equal items-per-branch. 16 cases, 3 warmups and 21 measurements per operation. Lookups issue 4,096 deterministic queries per sample with no allocation of query paths.

Source cap 8,192 scalars, 4,096 paths; duplicate/repeat cap 16,384 output values, also bounded by actual MAX_ITEMS and MAX_TOTAL_WEIGHT/2. Scalar-only, one input and one output alive at a time, no arbitrary command-line scale, no evaluation/rendering. Stop after an observed incremental requested-heap peak over 64 MiB (post-operation guard, not a process hard limit). Build jobs set to two in CI. Designed for a 16 GiB machine, but neither whole-application memory nor compiler peak is bounded by this benchmark.

## Operations

- build_validate: construct the public Tree and validate topology, includes path/value allocation.
- branch_hit/miss and item_hit/miss: direct borrowed branch/item calls, not evaluator nodes. Hit tests include existing empty branches for branch lookup, only nonempty for item lookup. Misses use an absent parent or invalid item index.
- clone: Tree::clone; validated_clone: apply_transform(None), which validates and clones.
- duplicate_data: run_list(DuplicateData) with repetition count 2; repeat_data: run_list(RepeatData) with target count 2 * input branch length. Both explicitly reconstruct output paths and validate topology, checking total budgets across branches. Not a graph-evaluator or GH runtime comparison; current NODES concatenates list cycles. Output count and sequence and preservation of the input are checked outside timing.

## Reproduce

On Windows PowerShell or Linux shell, from the exact checkout:

    git rev-parse HEAD
    rustc --version --verbose
    cargo --version
    cargo test --locked --example data_tree_cardinality_benchmark
    cargo run --release --locked --example data_tree_cardinality_benchmark > data-tree-cardinality.csv

Record CPU, OS, physical RAM, Rust version, power mode, build profile and SHA alongside CSV. The dedicated read-only Windows workflow runs only for same-repository Draft PR changes to this benchmark or its note/workflow and checks out the PR head, not the synthetic merge candidate. Existing Check is separate and may test the merge candidate; do not confuse them.

Timing is instrumented wall-clock nanoseconds per sample; divide lookup batch times by calls_per_sample for mean ns/call within the batch. p50 is the median, p95 nearest rank. Destruction, reporting and verification excluded; timings include allocator counter overhead and are not uninstrumented latency. Compare within same machine/profile. There is no timing assertion.

Memory is **requested live heap** counted by a benchmark-executable-only forwarding System allocator. Baseline includes runtime allocations and any retained input tree; incremental peak and retained values are maxima over measured samples relative to each sample baseline. Realloc accounts net requested-size changes, not transient coexistence inside System. Stack, allocator metadata/reserved pages, RSS/working set, GPU and shared backing outside the allocator are not measured. Do not interpret this as total process memory or extrapolate to geometry/Arc payloads. Output drop occurs after counters are read. Single-threaded scalar workload; avoid concurrently executing other benchmark cases.

## Evidence status

At authoring, local Cargo/rustc were absent and git transport could not resolve github.com. No native compilation, rustfmt, Windows/16 GiB execution or timing/heap values have been verified locally. No fabricated rows. The dedicated workflow records machine metadata and uploads CSV under exact checked-out head SHA; results are pending until an actual successful run and artifact are available. The standard Check for the starting main was reported pending (run 48285624337); auto-merge run 48285624381 was cancelled, not a build result. Draft remains unmerged. Do not infer success from older SHAs or skipped jobs.
