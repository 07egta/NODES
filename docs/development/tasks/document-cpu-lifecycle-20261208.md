# Desktop document CPU ownership audit (2026-12-08)

Baseline: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. Draft only; do not merge.

## Verified source findings

- Normal New/Open/Template already invalidated the preview cache; recovery
  cleared the evaluation and viewport but left the Arc-owned PreviewItem list
  in `NodesApp.preview_cache`. With a hidden panel, it could retain the previous
  mesh until another preview is built (or indefinitely if none is built).
- Canvas node lookup allocations and the minimap's CPU mesh persisted when a
  document was replaced while its canvas was hidden. The diagnostic index and
  inspected NodeId similarly persisted while the diagnostics window was closed.
- The current worker/evaluator, request mailbox, recovery files, clipboard
  contract, accepted 3DM export snapshot, GPU code and cache eviction policy
  are unchanged. A running worker may hold its own snapshot until cancellation
  is observed; this audit does not establish that all process memory is freed.

## Reproduction / measurement

```sh
cargo test --locked --bin NODES document_lifecycle -- --nocapture
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

The desktop fixture opens a saved mesh graph, evaluates it with the existing
real evaluator, drops that evaluator, builds the actual preview, then alternates
New, Open, recovery and Template 32 times. Weak ownership probes measure the
retained payload of the departing output mesh (vertex and triangle vector
capacities times element sizes) immediately after each boundary. They must
report zero; a failed open must leave the current document intact. Separate
canvas and diagnostic fixtures check dropped CPU drawing/index state and
preserved user preferences. This is a deterministic, targeted retained-payload
measurement, not process RSS, allocator overhead, worker or GPU usage.

For a physical Windows run, use the same large and small fixtures in a Release
build, warm up the UI, and record PrivateMemorySize64 and WorkingSet64 before
open, after evaluation, immediately after switching to the small document and
after the worker settles for each of 32 cycles. Keep window size, renderer and
preview mode fixed. Compare the same procedure and same machine on pinned main
and candidate, with the large preview hidden before switching. Report per-cycle
samples and the trend; allocator retention alone is not proof of live ownership.

## Coordination / current verification

Existing #1754 and #1730 own evaluation publication and cancellation fixtures;
#1196 async viewport preparation, #1194 canvas visibility, #1216 deleted-node
references, #1590 dirty/savepoint, #1219 cross-document clipboard and #937
evaluator cache accounting remain separate. Shared app/canvas hunks require
integration review, especially the recovery function and newly introduced
caches. No dependencies on unmerged PRs.

Local source review only; cargo/rustc/rustfmt absent and git DNS unavailable.
No executed Rust fixture, measured byte result, physical Windows result, or
green CI is claimed. Exact-head CI must be checked before any integration.
