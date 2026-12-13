# Mesh subdivision ownership and allocation audit

Pinned starting main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.
Refs #1361 and #262 (partial only). No merge or automatic issue closure.

## Scope and separation
- PR #910 already changes B-rep/SubD preview-to-mesh conversions to share an Arc; leave those nodes untouched.
- #1529 owns evaluator/Data Tree scratch, #937 owns cache budget, #996 owns independent mesh-generation algorithms; this patch changes only the existing midpoint Subdivide node, not those changes.
- Existing Value, persistence, port routing, logical weight/admission, midpoint ordering, validation and cancellation contracts are retained.
- For nonzero levels, borrow the first source, move each generated Mesh to the next step, drop the edge-count scratch before generating the output, and reserve the already-admitted final vertex count. No new geometry algorithms or mutable shared state.
- The previously accepted zero-level direct node boundary now returns the same validated Arc. The visible slider remains 1–3. The benchmark's zero-step case tests that boundary, not an advertised UI setting.
- Retained aliases cannot be mutated through an ordinary Arc; Arc::make_mut creates an independent copy. Logical evaluator weights remain unchanged.

## Reproducible measurements
The branch-specific benchmark workflow builds the exact starting main and pushed head in separate checkouts with the **same** benchmark source. Both use the existing CI toolchain, release profile, warm-up and 11 samples. It checks vertex count, triangle count and deterministic bit digest for every case. Results report p50/p95 and maximum additional live requested Rust heap from the instrumented System allocator. The input is already constructed before timing/peak reset; eight zero-step outputs are retained together. Timings include allocation instrumentation and validation; heap excludes allocator internal padding/transient realloc buffers, native allocations and process RSS. Not an end-to-end graph/GPU benchmark.

Manual reproduction from the candidate and a clean checkout of the baseline:
1. Copy examples/mesh_subdivision_transfer_bench.rs verbatim into the baseline examples directory.
2. In each checkout run `cargo run --release --locked --example mesh_subdivision_transfer_bench` on the same machine, saving stdout to separate CSV files.
3. Compare each case's vertex/triangle counts and digest, then p50/p95 and peak_delta_bytes. Record both exact SHAs, OS and compiler. No timing threshold is imposed.
4. Candidate regression: `cargo test --locked --test mesh_subdivision_transfer`.

For a 350×350 input grid the mesh payload is (351² × 24 + 245000 × 12) = 5,896,824 bytes. Eight retained zero-step copies would contain 47,174,592 additional payload bytes; the shared-output implementation avoids these vertex/triangle copies. This is a source/size calculation, not a measured heap or RSS result. Nonzero-level improvements must be measured.

At submission: direct clone failed DNS in the execution environment and Rust/Cargo were unavailable. Local compile, formatting, lint, tests and performance measurement are unverified. Check the exact-head CI and benchmark runs before merging.
