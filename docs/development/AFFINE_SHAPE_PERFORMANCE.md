# CPU affine shape mapping: exact-order optimization

## Scope

Based on main `f19b5ba7308be052fc06a8657c065667c6e0b027`. Existing [#896](https://github.com/07egta/NODES/pull/896) adds local-coordinate nodes and fixes reflection-safe Scale; this PR does not implement those changes. [#974](https://github.com/07egta/NODES/pull/974) covers Maths/Vector SIMD; this PR does not touch it. The generic nonlinear mapper retains its vertex validation; only affine mapping skips a redundant validation scan after verifying every mapped vertex.

* Rotate and RadialArray compute sin/cos once per item/array copy, also used for exact curve control points. No matrix reassociation or graph-level transform composition.
* The mapping loop uses contiguous 256-point chunks with the same cancellation stride and point order. The affine mesh path eliminates one full scan of already-validated output vertices, retaining size, index, triangle-degeneracy, and cancellation checks.
* Mirror preallocates both arrays at their known final lengths. Winding, offsets, keep behavior and validation are unchanged.
* No new dependency, unsafe CPU instruction, thread pool, FMA or GPU path. The optimizer may vectorize where legal; explicit SIMD and parallel mapping require native measurements and a cancellation/worker contract. Matrix fusion can change rounding/coordinate-limit behavior, particularly near large translations or degenerate triangles, and is deliberately not enabled.
* Exact NURBS curve geometry continues to be transformed through the existing affine API. Unsupported surface, solid, B-rep, and cage inputs remain unsupported by the generic item path; no NURBS evaluation changes.

## Regression and benchmark commands

```sh
cargo test --lib engine::affine_perf_tests
cargo test --release --lib engine::affine_perf_tests::bench_affine_million_vertices -- --ignored --nocapture
```

The native benchmark compares the pre-change item loop and optimized item path, including mesh face validation, for Move, Rotate, Scale, OrientFrames and Mirror. Four independent 250,000-vertex, 498,002-triangle grids yield 1,000,000 vertices and 1,992,008 triangles total. The existing 250,000 vertices / 500,000 triangles **per mesh** caps are not increased. The benchmark is not a full graph evaluation and does not bypass the graph weight budget. Each pair is checked for exact Value equality before timing; warmup and seven alternating-order samples are used, reporting the median and speedup.

Native Rust compilation, rustfmt, tests and performance measurement are **not executed in the editing environment** (no Rust toolchain or direct clone access). Results are pending; no speedup is asserted. Keep the PR draft pending native verification, including Windows on the target CPU. Compiler auto-hoisting may reduce the benefit of the trigonometry change in optimized builds; vertex-scan and allocation improvements must also be measured rather than assumed.

## Independent reference experiment (not NODES/Rust)

An equivalent standalone C mapping and validation loop was compiled using GCC 14.2 with `-O3 -fno-fast-math -ffp-contract=off` on an AMD EPYC 9V74 container (5 visible CPUs, single-threaded test). Four meshes of 250,000 vertices / 498,002 triangles each; alternating seven measurements, medians in milliseconds. All output vertex bit patterns and face indices matched between the C paths. This is only a directional check: allocator, compiler, callback and runtime behavior differ from Rust, and these figures must not be treated as NODES performance.

| Operation | Before (ms) | After (ms) | Ratio |
| --- | ---: | ---: | ---: |
| Move | 23.503 | 21.961 | 1.070x |
| Rotate | 24.429 | 22.160 | 1.102x |
| Scale | 23.593 | 21.888 | 1.078x |
| Orient | 27.226 | 25.727 | 1.058x |
| Mirror | 20.329 | 12.959 | 1.569x |

The native benchmark above remains the acceptance measurement. No claim of native speedup or compiled Rust test success is made.
