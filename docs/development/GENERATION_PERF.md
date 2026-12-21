# Bounded bulk generation

Baseline: `f19b5ba7308be052fc06a8657c065667c6e0b027`. Related: #405 (curve/surface coverage rather than bulk generation), #123 (exact curve arrays), #623 (array budgets), #370 (golden values), #974 (Math/Vector SIMD), #976 (scheduler).

- Preserve graph-wide MAX_ITEMS = 16,384 and weight budgets. Sequences, scatter and point-only grid controls now allow the existing item budget; combined grid counts are checked before allocation.
- Random/GhRange write directly to Vec<Value>. Series/Range preserve their formulas, with checked counts and bounded cancellation.
- Grids reuse row invariants; radial grids reuse the direction table (two trig calls per spoke rather than per point, except the single-ring fast path). Geometry arrays retain existing transforms and limits. PointArray avoids a duplicate coordinate list; PopulateMesh preserves its cumulative-area and RNG algorithm.
- No new worker pool, dependencies, unsafe code, GPU work or changes to matching/cache. Per-node parallelism is deferred pending measurements and coordination with the scheduler.
- A million elements in one output remains outside the graph contract.

## Reproduction

```sh
cargo test --locked --lib generation_regressions
cargo test --locked --release --lib generation_benchmark_reference -- --ignored --nocapture
cargo test --locked --release --lib generation_benchmark_candidate -- --ignored --nocapture
```

The two ignored benchmarks generate 1,048,576 values in 2,048 independent 512-item batches, matching the legacy workload. This is not a million-item graph. Repeat at least five times in the same release build, alternating reference/candidate; report median elapsed time and dispersion. For peak process RSS, run the already-built lib test executable independently under /usr/bin/time -v with each exact filter, or use Windows peak working set. Do not include compiler memory. Candidate timing includes small input setup overhead.

Analytical payload differences: Random/GhRange avoid an 8*n-byte temporary numeric vector (128 KiB at 16,384 items); PointArray avoids a 24*n-byte coordinate vector (384 KiB). Radial directions require 16*spokes bytes, skipped for one ring. These are not measured RSS values.

Validation status: source changes and regression tests prepared; Rust compiler and dependency checkout unavailable in editing environment. Build, test results, speedup and RSS remain unverified. Keep draft until CI and measurements. No single-node million-item claim.
