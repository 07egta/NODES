# glTF binary packing performance fixture

## Baselines and scope

- main inspected at `b6e148016e1a7a6c5827b76f21647addb8bc2685` has no glTF codec; no actual glTF timings can be measured there.
- Dependency/benchmark baseline: PR #952 at `00e4d8b386b7d8a799c5c208eb68ba31281952e0`.
- Separate stacked draft; do not merge into the dependency branch until its owner accepts it. No renderer, conversion formula, component-type selection, import, file format, or unrelated changes.
- #1434, #1726, #1728 are independent correctness audits; do not copy their fixtures or modify their branches.

## Repeatable before/after measurements

Use the same machine, Rust version, Cargo.lock, release profile and CPU/power settings for both. In a checkout of this PR:

```bash
git worktree add --detach ../nodes-gltf-before 00e4d8b386b7d8a799c5c208eb68ba31281952e0
cp tests/gltf_buffer_perf.rs ../nodes-gltf-before/tests/
(
  cd ../nodes-gltf-before
  NODES_GLTF_PERF_OUT="$PWD/perf-before" cargo test --locked --release --test gltf_buffer_perf benchmark_payload_export -- --ignored --nocapture
)
NODES_GLTF_PERF_OUT="$PWD/perf-after" cargo test --locked --release --test gltf_buffer_perf benchmark_payload_export -- --ignored --nocapture
python3 tests/fixtures/gltf_buffer_perf/verify.py ../nodes-gltf-before/perf-before perf-after
cargo test --locked --test gltf_buffer_perf
```

For Windows PowerShell, set the environment variable with `$env:NODES_GLTF_PERF_OUT = "absolute path"` before the cargo command. Run the Khronos CLI validator on all four emitted files from each version as well. The Python verifier reconstructs every float32/index byte independently, checks alignment, lengths, counts, bounds of each view, component types and compares complete outputs byte-for-byte. It is fixture-specific, not a general conformance validator.

The benchmark prints medians of eleven samples after warmup for native packing, both GLB encodes and both embedded glTF encodes; no fixture construction or disk I/O in timings. It prints native BIN capacity and file sizes; repeat on an idle system. Measure peak RSS separately in separate processes if required (compilation excluded).

## Static payload accounting (not measured wall time or RSS)

The fixture contains 245,002 vertices and 400,002 triangles. POSITION is 2,940,024 bytes, indices 3,300,012 bytes and inter-body/final padding 4 bytes: 6,240,040 bytes of native BIN.

- Prior GLB: copies the source buffers to a staging BIN and then copies staging BIN into the final output; new GLB: writes source buffers directly into the pre-sized final output. One full padded BIN staging allocation (at least 6,240,040 bytes for this fixture) and one payload pass are removed. Multi-buffer repacking retains the same intermediate alignment and logical length before final chunk padding.
- Native BIN: preflight count-only scan, one fallible exact capacity reservation, no capacity growth during valid payload packing. Previously grew as bytes were appended. The metadata arrays are also sized from body count.
- Embedded URI: reserve exact encoded string length and move the string into Value::String instead of serializing it through json!. JSON serialization and returned file bytes still require allocations.
- These are analytical reductions, not timing results. The actual runtime, Rust tests and Khronos validation must be verified; no speedup percentage is claimed. Preflight may report a later invalid mesh count before an earlier malformed coordinate; valid-input output and cancellation/error rejection are retained.
