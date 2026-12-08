# CPU document lifecycle regression

Base: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. Scope: successful Open/New/Template/recovery replacement, CPU UI ownership only. Failed opens leave the live document untouched. Accepted deferred 3DM exports retain their own snapshots; no evaluator cache capacity, scheduling, GPU memory or serialization changes.

Findings on base:
- Normal replacement cleared the preview cache; recovery did not. A hidden viewport could retain the previous `Arc<Vec<PreviewItem>>` indefinitely until another preview was built.
- Canvas node-index allocations and the CPU minimap drawing were retained until another visible draw; a closed diagnostics panel similarly kept its previous node index.
- Unaccepted non-3DM pickers, export/import node IDs and the G-code estimate were not consistently retired on replacement. IDs can be reused by another document.

Regression: 24 cycles across native open, new and recovery, each with a 100,000-vertex / 60,000-triangle synthetic preview payload. A failed open is attempted before each accepted replacement. `Weak` checks actual ownership; capacity times element size measures the old payload's allocated vector bytes, not RSS or allocator overhead. The fixture does not submit to the evaluator, so it isolates UI retention. Hidden canvas/diagnostics tests verify release without requiring another paint. 

Run:
```sh
cargo test --locked --bin NODES project_cpu_lifecycle_tests -- --nocapture --test-threads=1
```

For process-memory comparison, run the same application build on Windows with identical saved large projects, alternate open/new/recovery at least 24 times, sample private bytes and working set after each settled evaluation, and compare baseline and candidate in separate fresh processes. Allocator caching can keep RSS elevated even when Rust ownership is released. This process-level test and the Rust fixture have not been run in the authoring environment (no Rust toolchain or network checkout); do not treat the fixture size or expected zero retained bytes as observed results.
