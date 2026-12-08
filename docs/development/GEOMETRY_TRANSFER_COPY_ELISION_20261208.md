# Geometry transfer copy-elision (2026-12-08)

Pinned starting main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.

## Scope

- Existing graph geometry values already use immutable `Arc`; ordinary connected inputs use `Cow`. Do not replace the Value/Tree layout, persistence, scheduling, cache policy, or port contracts.
- Merge: a singleton branch forwards the existing mesh allocation after the original size guard. Common output validation and logical weight accounting remain in place. Multiple parts preflight cumulative limits and reserve the final two buffers once; order and index offsets are unchanged.
- Camera Obscura: the mapped mesh already owns fresh vertices/faces. Reverse winding in its existing triangle buffer using safe `Arc::make_mut`; if sharing ever changes, copy-on-write protects aliases. Check cancellation while flipping. No unsafe code or new dependencies.
- Relevant actual PR patches inspected: #937 (cache), #934 (remote indexing), #1130 (native ports), #1529 (borrowed tree/scratch), #979 (affine kernels), #841 (circle intersection), #1554 (point coordinates), #1181 (evaluator measurements). Shared files have disjoint intended hunks; resolve any integration context conflicts during owner review. No unmerged dependencies.

## Evidence

The integration tests check singleton fanout pointer identity, mutation isolation, edits and warm/cold parity, multiple-part order/offsets, sparse/empty paths, positive and negative winding, and cancellation. Run:
```sh
cargo test --locked --test geometry_transfer_copy_tests
```

Deterministic payload arithmetic, **not measured RSS**: a 400 x 400 camera grid has 160,000 vertices and 318,402 triangles. The eliminated intermediate allocation is 160,000 x 24 + 318,402 x 12 = 7,660,824 bytes (7.31 MiB), excluding metadata and allocator slack. The previous input + mapped mesh + flipped mesh held three payloads at the flip; the unique-owner path holds two. In a singleton Merge, each additional consumer avoids one complete vertex/index payload; logical weight limits do not change.

The path-scoped comparison workflow builds the same example source at the exact pinned base and PR head in the existing optimized dev profile. It alternates five AB/BA pairs for singleton fanout, multi-part merge and inversion, each process evaluating three times. It requires equal bit-based digests and logical output counts, and records median elapsed time, median process peak RSS (GNU time, KiB), unique output payload bytes, raw samples, and exact SHAs in an artifact. It does not enforce a timing threshold on shared CI hardware. Process RSS includes the runtime and fixture and is not a pure allocator peak; Windows physical-machine measurements are a separate follow-up.

No local Rust toolchain or repository network access was available in the authoring container. Compilation, tests, RSS, and timing measurements are unverified until the GitHub jobs complete. Do not report the structural byte estimate as a measured performance gain.
