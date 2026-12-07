# Preview shape dispatch (2026-12-07)

Base: `f19b5ba7308be052fc06a8657c065667c6e0b027`. Scope: existing B-rep transformed-copy meshing; no change to the graph scheduler, tessellation mathematics, canonical mesh tolerance, LOD, renderer, GPU upload, file schema or export.

## Findings

* `src/app.rs::Worker` already runs evaluation and diagnostics off the UI thread. Its revision gating adopts intermediate completed snapshots and invalidates on document replacement (see #776 and `src/live_preview_tests.rs`).
* `SurfaceValue::new` eagerly calls `Surface::tessellate(24,24,stop)`; `BrepValue::new` eagerly calls `display_mesh`. The latter supplies STL, topology validation and downstream modeling, not merely the screen. Therefore swapping in a coarse mesh or delaying construction would change the value contract.
* `kernel_ops::transformed_copies` previously divided shapes into fixed chunks, spawned new scoped threads for each chunk, passed a never-cancel predicate into every job, and waited for the entire chunk. Cancellation between a transform and mesh generation was lost, and one slow shape could idle other workers.
* PR #935 is native tessellation quality, #898 is UI scene/topology profiling, #937/#838 are engine changes. #897 also edits kernel_ops.rs but in exact_area, not the copy dispatcher. #910 lists kernel_ops.rs among many files; inspect actual conflict on integration.

## Change

Use a bounded shape dispatcher for this existing array path. At most eight worker lanes (or serial on one core), an atomic next index, bounded result mailbox, cancellation polling on the caller, cooperative cancellation checks in the existing kernel bridge, and stable input-ordered publication. No partial or cancelled output is returned. The earliest input-order error wins; the unclaimed suffix is skipped. Thread-start failure falls back to remaining workers or serial execution. Native tessellation calls themselves are not preemptible; a final in-flight call may delay cancellation, and the existing evaluation worker still owns UI publication. No priority by visibility, UI progress or independently scheduled coarse/fine preview is added in this increment.

## Validation

Local environment lacks Rust/Cargo and direct GitHub networking. No native tests, CI results, GUI timing, measured speedup or large-model claim yet. Tests added for input order, exactly-once claims, caller-only cancellation, deterministic errors, panic isolation, empty/serial paths, removal of the fixed-chunk barrier, canonical sphere-array mesh/closure equivalence, and an isolated existing NURBS surface preview job. The latter does not change production NURBS evaluation.

Run:
```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --lib kernel_ops::preview_batch
cargo test --release --locked --lib benchmark_preview_dispatch -- --ignored --nocapture
cargo test --release --locked --lib benchmark_preview_brep_loft_batch -- --ignored --nocapture
```

The ignored dispatch benchmark uses deliberately skewed synthetic work to measure the old chunk barrier versus dynamic dispatch. It is not a NURBS/B-rep geometry or UI benchmark. The second benchmark compares the old and new dispatchers using 64 copies of the existing three-section loft fixture, records total mesh generation time and triangle count, and checks matching canonical meshes. Compare real production graph edit-to-first-preview and final-preview timings using the existing stock preview benchmark; measure obsolete work and UI frame times on Windows, including document switches and continuous drag.

Remaining: isolate a viewport-only representation from canonical Surface/B-rep meshes before implementing coarse/fine preview, per-revision visible-shape prioritization and progress. Do not reuse coarse display meshes for export or native validation. Keep draft until CI and review.
