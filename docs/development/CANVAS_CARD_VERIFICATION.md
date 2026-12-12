# Card visibility verification (follow-up to #1194)

Start-of-task main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.
The existing draft #1194 owns the card visibility implementation; its head
advanced from `82d4dc33d769a4857865cebc1b6b1654bb95b4ce` (Check failed
at rustfmt) to `1eb752752ef2b9debff7b539e06b24030b0f64f4` (formatting fix).
While this follow-up was in progress, #1194 advanced again to
`d15d09393d222468746260f2ae84f164fe5c0237`, adding its own scalar switch, fixed-zoom 1k/10k comparison
and spanning-group fixture. This branch adopts those changes without a
force push or changes to the parent, and retains only the additional dense
path, selection-ring test and alternating continuous-zoom benchmark.
At review, main had six intervening commits and no changes to these canvas
files. Integrate only after coordinating the parent with main.
No wire, minimap, group renderer, graph, persistence, or dependency changes.

## Changes
- When both indexed axes cover the entire graph, traverse cached bounds in
  graph order instead of sorting the full set of visible indices.
- Reuse the parent's test-only scalar path through the same real canvas
  painter, with alternating continuous pan/zoom timings (1k/10k, wired/unwired).
- Dense graph-order regression and selected-card ring re-entry regression.
  The parent's spanning-group fixture remains unchanged and is run in CI.

## Reproduction
```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --bin NODES cached_card_layout
cargo test --locked --bin NODES offscreen_selected_members_keep_crossing_group_visible
cargo test --locked --bin NODES card_culling_preserves_selected_ring_on_reentry
cargo test --release --locked --bin NODES benchmark_canvas_card_frame_comparison -- --ignored --nocapture --test-threads=1
```

Both benchmark modes reuse the parent's test-only visibility switch (including
its reused scratch allocation) and share rendering, including the overview
decorations; only enumeration changes, so the comparison isolates the card
path, not the complete parent-vs-main speedup. It retains existing wire
and minimap work. CPU-only wall time includes egui draw and tessellation;
it is not CPU utilization, GPU FPS, or measured physical Windows latency.
P50/P95/P99, mean and shape counts are emitted by the executable; no speedup
is asserted and no measured numbers are invented. O(N) cache validation and
wire/minimap traversal remain. For Windows physical verification, repeat
both scenarios on the same machine and build, record process CPU%, frame
time percentiles, DPI, zoom, GPU driver and visible node counts; exercise
selection, re-entry at edges and group dragging. Local Rust compiler and
direct GitHub DNS are unavailable in the authoring environment.
