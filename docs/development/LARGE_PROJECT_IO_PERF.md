# Large project I/O measurement (fixture only)

Baseline inspected: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`. Related open work: #1118 (tagged save/migration), #939 (v1 integrity), #1163 (rejected document inspection), #1179 (data preservation gate). Do not change their codec contracts or close #1045.

## Workload

- v1: 10,000 authored nodes, 7,500 ordinary wires, Japanese names, finite numeric parameters.
- Tagged v2: 10,000 authored nodes, 7,500 ordered wires, 3,000 secondary XYZ wires; transient lowering remains within the 16,384-node limit.
- Full round-trip equality, deterministic tagged bytes, exact previous-file backup, invalid-save preservation and strict v1 refusal of tagged data. This is synthetic graph I/O, not a large baked-geometry or native fan-in claim.
- Timings: one warmup, nine samples, median and max wall clock. Setup, fixture assertions and verification are outside the timed interval. Atomic saves include flush/sync/rename. v2 encode + atomic bytes is a composition of existing public APIs, not a claim about the normal GUI or #1118's manual tagged save.
- Linux memory: process-wide VmRSS and VmHWM (KiB), before and after each phase. HWM includes fixture construction, previous phases and allocator retention; not the incremental heap peak. Each format runs in its own test process for CI. Non-Linux reports None. OS cache is warm, not a cold disk benchmark.

```sh
cargo test --locked --test large_project_io_perf
cargo test --locked --test large_project_io_perf benchmark_legacy_10000 -- --ignored --nocapture --test-threads=1
cargo test --locked --test large_project_io_perf benchmark_tagged_10000 -- --ignored --nocapture --test-threads=1
```

Use the same profile, hardware, compiler, temp filesystem and fixture on both revisions. Record the actual tested SHA, output and runner metadata. No timing threshold or speedup is asserted before paired measurements. For release measurements add --release to both commands.

## Existing behavior and follow-up

Main already uses a 128 KiB BufWriter, bounded streaming pretty serialization, flush, sync_all and rename. Normal v1 decode parses once on success. Avoid reverting these improvements. Candidate follow-ups after #939/#1118 reconciliation: bounded capacity reservation for read_project_bytes (retain the read limit and file checks); remove redundant tagged header parsing only with error/version parity; reduce transient validation clones only with unchanged wire/order/cap/atomicity guarantees. Measure manual backup separately from plain replacement. Do not replace sync_all or the backup transaction with weaker semantics.

The stock-example benchmark remains unchanged. Standard Check workflow must pass fmt/check/strict Clippy/test on the merge candidate; the separate fixture workflow measures the exact PR head. No local timings or CI pass are claimed by this fixture-only PR.
