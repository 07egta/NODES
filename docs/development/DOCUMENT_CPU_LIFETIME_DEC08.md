# Document CPU lifetime regression (2026-12-08)

Pinned main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. Existing #1754 changes publication policy,
#1730 audits cancellation/resubmission, #1196 changes preview preparation,
#937 owns cache capacity, #1674 short UI resource lifetimes, #1590 dirty
savepoints, and #1011 preserves accepted 3DM exports. This draft is limited
to the successful desktop document boundary; reconcile shared app.rs hunks
rather than stacking or merging these independent drafts blindly.

## Findings

- Recovery reset the evaluation/viewport but omitted preview-cache retirement.
- Hidden canvas node indices/minimap and hidden diagnostics index could keep
  the outgoing node data until a future render.
- Unaccepted picker actions can retain old node IDs and suggested destinations;
  a G-code estimate can survive a project switch.
- A worker's evaluator lived across documents. Identical node IDs and semantic
  keys can keep the same CPU mesh Arc alive across independent projects.
  Reinitialize the evaluator only on the first valid request of a new document
  epoch. Ordinary edits/undo and cache admission/eviction rules are unchanged.
  Cooperative cancellation is still asynchronous; a running kernel can retain
  the old request until it returns. No new worker thread or GPU policy.

## Reproduction / measurement

```powershell
$env:NODES_MEASURE_DOCUMENT_MEMORY = "1"
cargo test --locked --bin NODES document_lifecycle_tests -- --nocapture --test-threads=1
```

```bash
NODES_MEASURE_DOCUMENT_MEMORY=1 cargo test --locked --bin NODES document_lifecycle_tests -- --nocapture --test-threads=1
```

32 saved-document open/recovery cycles with real worker settlement, reused
node IDs, identical sphere geometry, distinct numeric sentinels, failed-open
control, new empty document, Weak<Mesh> and preview Arc ownership. Render
the canvas/minimap and diagnostics before hiding them and replacing the
document. Also verify normal same-document cache reuse. Record retired mesh vertex
and triangle buffer capacity in bytes (not allocator overhead; zero live
retired payload is a deterministic assertion). Optional Linux VmRSS or Windows
working set/private bytes are process-wide informational observations only;
record raw output and environment. For a main-versus-candidate comparison,
backport only the compatible sampling harness; the new regression also uses
candidate-specific state and deliberately fails against the old lifecycle.
Allocator RSS can remain high even after all owned allocations are freed.
Accepted 3DM snapshots remain intentionally owned until their write completes.

The dedicated document-lifetime workflow checks out the exact PR head and
runs the isolated test with process sampling enabled on Linux and Windows.
Its logs are evidence only when the run and test actually complete.

Local Rust toolchain and direct git network access unavailable: the fixture,
formatting, Clippy, Linux/Windows CI and physical GUI memory measurements have
not been executed locally. This document records a reproducible protocol, not
invented memory savings. No claim that all egui widget memory, event callbacks,
GPU allocations, or long-running kernels are leak-free.
