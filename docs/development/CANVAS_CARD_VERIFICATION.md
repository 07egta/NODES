# Card visibility verification (follow-up to #1194)

Start-of-task main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.
The existing draft #1194 owns the card visibility implementation; its head
advanced from `82d4dc33d769a4857865cebc1b6b1654bb95b4ce` (Check failed
at rustfmt) to `1eb752752ef2b9debff7b539e06b24030b0f64f4` (formatting fix).
This follow-up is stacked on that exact head, not a replacement PR.
At review, main had six intervening commits and no changes to these three
canvas files. Integrate only after coordinating the parent with main.
No wire, minimap, group renderer, graph, persistence, or dependency changes.

## Changes
- When both indexed axes cover the entire graph, traverse cached bounds in
  graph order instead of sorting the full set of visible indices.
- Test-only original scalar enumeration through the same real canvas paint
  path, with paired continuous pan/zoom timings (1k and 10k, wired/unwired).
- Dense graph-order regression and headless selected-card/group regression,
  including a group spanning the view with its members outside the viewport.

## Reproduction
```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --bin NODES cached_card_layout
cargo test --locked --bin NODES card_culling_keeps_selection_and_spanning_group
cargo test --release --locked --bin NODES benchmark_canvas_card_frame_comparison -- --ignored --nocapture --test-threads=1
```

Both benchmark modes share rendering, including the parent PR's overview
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
