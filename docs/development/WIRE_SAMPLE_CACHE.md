# Wire drawing: sample reuse (10,000 edges)

Base: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`. Independent draft; #803 already owns tighter control-hull culling on an older base. Reconcile its overlapping hunk, do not merge both blindly. #1007 and #1154 own interaction changes; do not replace their edge identity logic. Current main still uses the legacy primary output (NodeId) and destination input key; the cache has no graph identity or value and does not implement the pending multi-output model. Preserve the endpoint and port identity from that model when integrating.

## Behavior
- Actual cubic control hull plus 14 px margin; reverse and crossing wires remain visible.
- Reuse the same four controls for native solid/double curves, fixed 41-point dashed/empty samples and hover distance. Constant Bernstein weights retain the original arithmetic order.
- Cache only sampled geometry by exact screen endpoint bits, not by source node or destination input. No stale styling, selected state or connection data. Shared endpoints may share geometry but edge interactions remain distinct.
- A local endpoint edit invalidates only changed sampled curves. A pan or zoom changes screen endpoints and may invalidate all affected samples; no unsafe approximate translation. Egui's native solid curve tessellation and dashed clipping still run per frame.
- Retain only samples used in the latest frame; cap at 16,384 entries (about 5.1 MiB raw vertex payload, plus keys/table overhead); scratch fallback at capacity. No model, card rendering, wire selection or dependencies changed. Full edge traversal and output fanout counts remain.

## Reproduction
Existing Check runs fmt, check, strict Clippy and all-target tests. The nonignored 10k cache regression requires 10,000 / 0 / 100 generated samples for cold / unchanged / 1% endpoint edit; compares legacy vertices and verifies eviction. Other regression checks cap and hull. These are expected counts, not measurements until executed.
```sh
cargo test --locked --bin NODES wire_cache_ -- --nocapture
cargo test --release --locked --bin NODES benchmark_canvas_wires_10000 -- --ignored --nocapture
```
The latter measures p50/p95 headless CPU canvas frame times including egui tessellation with exactly 10,000 graph connections and a separate legacy vs warm sampling microbenchmark. No GPU present/FPS or Windows hardware claim. No native compiler or direct clone available in authoring environment; final SHA CI and release timings required before merge.

The separate `Wire performance (exact head)` workflow is scoped to changes to the performance fixture or its workflow, checks out the PR head SHA explicitly, runs formatting and the focused regressions and records dev-profile benchmark timings in the job log and step summary. The existing Check still validates the merge candidate. Dev and release timings must not be conflated.
