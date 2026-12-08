# Document CPU ownership boundary

Pinned main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.

## Scope

The existing desktop worker owns one Evaluator for the lifetime of the app. Its cache
uses document-local NodeId and input keys; opening a different file with the same
graph can reuse the previous document's mesh allocations. Invalid graph evaluation
can also return before the normal absent-ID cleanup. Retire the evaluator on the
first accepted request of a new document, without changing its cache size,
admission, eviction, or same-document edit policy. Cancellation and result revision
adoption are unchanged. Cooperative cancellation still determines when a running
old request can finish; no claim of immediate release from a blocked kernel.

Clear canvas index/minimap and popup state and diagnostic navigation even when their
panels are not rendered. Preserve canvas preferences and diagnostic filters.
New/Open/Template and recovery call the same existing lifetime hooks.
The existing G-code editor reset and accepted export ownership are unchanged.
No new event subscription framework, GPU changes, dependency or file format changes.

## Coordination

- #1146 owns recovery persistence and already includes recovery preview_cache release;
  do not duplicate that fix. Its restore_recovery extraction must retain the new
  three lifetime hook calls on integration.
- #1730 owns cancellation/stale result test coverage; this fixture concerns actual
  allocation ownership after settled switch, not cancellation latency.
- #1194 owns canvas card layout/minimap rendering optimization; shared canvas.rs
  integration must preserve both. #1184 and #937 own evaluator cache policy/fixtures;
  no engine.rs changes here. #1674 and #1015 own Windows process/GUI telemetry.

## Validation

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --bin NODES document_cpu_ownership_tests -- --nocapture
cargo test --locked --bin NODES document_canvas_ownership_tests -- --nocapture
cargo test --locked --bin NODES closed_diagnostics_retires_document_navigation -- --nocapture
```

The real-file fixture switches between two projects with the same sphere IDs/inputs
and different number values 12 times, then creates an empty document. It tracks
Weak<Mesh> and sums the capacities of the vertex/triangle buffers of still-live
old meshes in bytes. It does not hold strong references to those meshes. The same
document first exercises a warm evaluation. This is a measured tracked-payload
metric once the test runs; not total allocated heap, allocator RSS, Windows private
bytes, GPU memory or a proof that all leak classes are absent. The test prints
before/after values on successful runs. Expected after values are zero, not actual
measurements until executed. An attended Windows NODES process counter run remains
required for whole-process conclusions.

Local environment lacks Rust/Cargo and direct Git DNS. Tests, formatting, Clippy
and runtime memory values are not verified locally. Review exact-head CI before
any integration. Do not merge this Draft.
