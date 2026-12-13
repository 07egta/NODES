# Canvas pointer hit index (2026-12-08)

## Scope
Pinned main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.
Independent Draft, no merge. No change to node-card drawing, egui registration order, wire rendering, 3D viewport picking, connection API, persistence, graph structure, minimap or dependencies.

Existing work inspected: #1194 (card visibility/layout, shared canvas integration review), #997 (captured drag gestures), #1587 (DPI hit-position fixtures), #1444 (port menus), #1664 (shelf drop; the scalar point_over_card signature is retained), #1610 (anchor changes), #1007 (wire hover/feedback), #975 (3D pick index). No dependence on an unmerged branch. Shared canvas hunks need reconciliation if adjacent PRs land.

## Algorithm
Cache two sorted anchor-index arrays and a position/kind/ID/order snapshot. For a positive finite transform, binary search the conservative padded range using the same forward f32 arithmetic as the actual screen rectangle. Choose the shorter axis range. Retain the exact legacy rectangle predicate, port radius, clipping, distance, invalid-target priority, stable node ID/input-key tie break and linked-input lookup. Card/body/output widget painting and registration stay untouched; this change does not introduce a new z-order. Small graphs (<64 nodes) and invalid/nonfinite transforms or geometry use the original scan. Dense overlap can still require a full candidate scan.

The mutable public graph has no authoritative layout revision, so exact O(N) cheap snapshot validation remains on the first pointer query per frame. This is not a claim that the whole UI is sublinear. A layout change rebuilds both axes (O(N log N)); subsequent queries on the same snapshot reuse the index. Group motion invalidates the snapshot before later queries in that frame, and ordinary card drags are observed at the next frame boundary. No validation occurs merely because a canvas frame exists.

## Reproducible broad-phase comparison
Independent arithmetic check of the deterministic benchmark grid (300 x 165 world units, mixed Number/Add/Reroute, zoom 1, 256 queries alternating input-row and empty gap). It evaluated candidate counts and checked exact padded-card containment against the selected broad-phase slice. This is an independent calculation of candidate work, not a compiled Rust benchmark or full UI frame timing.

| Nodes | Scalar visits | Indexed candidates | Mean candidates/query | Reduction | Missed padded cards |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 100 | 25,600 | 1,280 | 5 | 95.00% | 0 |
| 1,000 | 256,000 | 3,968 | 15.5 | 98.45% | 0 |
| 10,000 | 2,560,000 | 12,800 | 50 | 99.50% | 0 |

The indexed column excludes snapshot validation, sort/rebuild, binary searches and narrow-phase port checks. These counts are not a speedup factor. Exact Rust timings remain unmeasured.

## Validation and handoff
- Run focused tests: `cargo test --locked --bin NODES canvas::hit_index::tests`.
- Run paired release benchmark: `cargo test --release --locked --bin NODES benchmark_pointer_hit_index -- --ignored --nocapture`. Reports scalar, cached query, and validation-plus-query time separately with candidate counts for 100/1k/10k nodes. The paired scalar and indexed functions use the same snapshot and unchanged narrow-phase predicate.
- Run `cargo fmt --all -- --check`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --all-targets --locked`.
- Verify actual Windows GUI on overlapping cards, multi-input Add, reroute, captured wire release, zoom/pan, group drag and project restore. Existing egui tests are retained.
- Local environment has no cargo/rustc and direct git DNS failed. Compiled tests, formatter, Clippy, native Windows interaction and Rust wall-clock measurement are pending; do not merge based on the arithmetic check. Record exact head SHA and CI results in PR.
