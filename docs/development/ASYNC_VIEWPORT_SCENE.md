# Async viewport scene preparation (2026-12-08)

Base main: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`. Scope: UI-only scene preparation, not exact geometry or canonical tessellation. The existing evaluator already runs off-thread, and `Surface::preview` / `Brep::preview` provide canonical meshes. Before this change, `Viewport::ensure_scene` expanded the preview meshes, computed normals and ran print diagnostics synchronously in `show_shared` and Fit. This PR moves that scene build to a single lazy worker; it does not change subdivision, topology, normals, or export.

## Scheduling and ownership

- One worker per desktop viewport for its lifetime (including document resets), at most one running job and one undelivered latest snapshot, using the existing latest-channel mailbox. One undelivered result. Latest adopted evaluation / visible selection-mode snapshot supersedes previous work. Intermediate evaluation remains permitted by the existing evaluator contract; raw edits with no new adopted evaluation do not discard the last completed scene.
- Cancellation is checked before building, between values, every 256 iterations in mesh bounds/normal-expansion loops, before and after diagnostics, and at publication. UI independently validates the pending ticket for the exact shared item list. A document reset cancels but reuses the worker, rather than accumulating detached workers. An old scene can be displayed while pending, but picking, box selection and cage editing require the exact installed snapshot plus a current evaluator revision. Empty/error results clear the previous scene; Fit waits for completion.
- The worker uses the same mesh sampling, curve/gcode expansion and persistence::mesh_stats_refs. Mesh expansion now checks cancellation in its major loops without changing sample or normal arithmetic. Allocation, sorting and the existing print-diagnostic call cannot yet be interrupted internally; cancellation latency is therefore not strictly bounded by wall-clock time. Fingerprinting, input-list cloning, scene exchange/drop, raster projection and texture upload are still UI-thread work. No speedup or 60 FPS claim before measurements.
- Startup thread failure or worker disconnection shows a failure rather than falling back to a heavy synchronous build. Existing synchronous cache tests keep the legacy plain viewport explicitly; independent tests exercise actual async dispatch, supersession, document reset and matching scene geometry.

## Verification

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
cargo test --locked --bin NODES scene_worker -- --nocapture
cargo test --locked --bin NODES async_viewport_installs_only_the_current_adopted_revision
cargo test --release --locked --bin NODES benchmark_async_scene_latency -- --ignored --nocapture --test-threads=1
cargo test --release --locked --bin NODES benchmark_async_preview_frame_latency -- --ignored --nocapture --test-threads=1
```

The ignored benchmark reports synchronous preparation, initial submission, maximum poll time and end-to-end completed scene time for 2,048 / 100,352 / 320,000 source faces. The second ignored benchmark measures actual headless egui app frame time for a sphere edit, both synchronous baseline preparation and async preparation. Neither is native input-to-frame latency; for Windows/Intel Arc, repeat real slider dragging, orbit and Fit with a large model and record frame-time p50/p95/p99 plus completed preview latency and stale-pick checks. Run baseline and candidate on the same machine; no measured results yet.

## Coordination

#973 modifies kernel_ops/preview_batch (B-rep canonical dispatch); its observed head e9d322474f6e9348e7e7894f1bf1366f5026d33c failed Check formatting, subsequent check/Clippy/test skipped (run 47780927890). #935 owns native CDT quality; #1141 owns periodic seam tessellation; #1175 overlaps viewport sampling, #975 overlaps projected picking, #898 overlaps diagnostics, and other viewport/UI PRs may conflict. This PR adds cancellation checkpoints to add_mesh only; sampling, normal arithmetic, projection, native tessellation, persistence and evaluator algorithms remain unchanged. Reconcile app/viewport hunks with those branches at integration; do not merge automatically. Local cargo/rustc and direct GitHub DNS are unavailable; target-SHA CI and manual timing are required.
