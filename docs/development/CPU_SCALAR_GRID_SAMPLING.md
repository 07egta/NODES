# CPU scalar grid sampling audit

Base: `b6e148016e1a7a6c5827b76f21647addb8bc2685` (main at task start).

Scope: `mesh_scalar_field`'s existing two-plane CPU fill only. The dense legacy gyroid path, scalar shape operations, public callbacks, marching tetrahedra, edge cache, mesh size limits and graph scheduling are untouched. Existing GPU drafts #1125/#1502, primitive #1308, blend #1311, extraction fixture #1314, ShrinkWrap #1081 and hybrid #1144 were checked by actual changed paths. No unmerged dependency.

## Contract and optimization

- Keep the original half-cell formula, clipping and positive tie policy; preserve x-fastest order, field error propagation, and cancellation before each row.
- Validate extent and resolution (8–64) before size arithmetic. Never allocate a dense 3-D field or increase the resolution cap.
- Precompute the common coordinate and box-clipping term for each of at most 66 axis positions; reuse the two existing f64 planes and write contiguous mutable row slices. The old per-sample coordinate formula and ring modulus are removed from the fill, not from the extractor.
- Keep sampling serial: the existing public field and cancellation callbacks are not required to implement Send/Sync, and may be stateful or thread-affine. Requiring Sync, parallelizing callbacks without consent, or delaying error/cancellation ordering is not compatible. A separately opt-in parallel API for proven pure fields should be benchmarked independently.

## Reproduction

```sh
cargo test --locked --lib scalar_sampling
cargo test --release --locked --lib scalar_grid_sampling_benchmark -- --ignored --nocapture --test-threads=1
# Standalone sampling test (no crate dependencies):
rustc --edition=2024 --test -O src/nodes_shape/scalar_sampling.rs -o scalar-sampling-test
./scalar-sampling-test --test-threads=1
./scalar-sampling-test --ignored --nocapture --test-threads=1
```

The benchmark compares the frozen main sampling loop with the actual new helper, including buffer allocation and axis preparation, for affine, sphere and gyroid fields. Median of seven interleaved trials after warmup; milliseconds per full grid; no timing assertions. The fixture checks bitwise ring-buffer equivalence, coordinate/call order, clipping, zero ties, invalid dimensions, cancellation and first error. Existing implicit meshing tests remain unchanged.

Theoretical payload memory (not measured RSS or allocator peak), with side = resolution + 2:

| Resolution | Samples | Existing heap bytes | New heap bytes | Extra fixed scratch (64-bit) |
|---:|---:|---:|---:|---:|
| 8 | 1000 | 1600 | 1600 | 1072 |
| 16 | 5832 | 5184 | 5184 | 1072 |
| 24 | 17576 | 10816 | 10816 | 1072 |
| 32 | 39304 | 18496 | 18496 | 1072 |
| 48 | 125000 | 40000 | 40000 | 1072 |
| 64 | 287496 | 69696 | 69696 | 1072 |

The two-plane heap footprint is unchanged, and the helper uses a fixed 66-pair axis array plus side and step (1072 bytes on 64-bit). This is not a claim of memory reduction against already streamed main. Per-grid coordinate expressions decrease from 3 × side³ to side; actual wall-clock improvement depends on compiler and field cost. No measured timings are claimed until the standalone or Cargo benchmark has run. Full mesh memory and timing are outside the sampling-only benchmark.

Local full build was unavailable (Rust toolchain and GitHub network unavailable in the execution container). Exact PR-head CI and measured Windows/Linux timings must be recorded separately before review/merge.
