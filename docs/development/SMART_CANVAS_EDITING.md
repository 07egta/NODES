# Smart canvas editing — audit and handoff

Base: `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd`. Scope: #32, #264, #626, #629, #630. Independent partial changes; do not close the Issues yet.

| Issue | Main / other PR | This change | Remaining |
|---|---|---|---|
| #32 | main already has multilingual normalized aliases, cached fields, type signatures; [#954](https://github.com/07egta/NODES/pull/954) adds indexed scoring | explicit exact declared type facets, using current rank | all readings/aliases, integrated #954 performance |
| #626 | main opens typed suggestions on release, [#884](https://github.com/07egta/NODES/pull/884) improves ranking and keyboard port choice | facets also respect existing wire compatibility | opposite-direction and multi-port socket work is separate; integrate #884 and GUI Undo/IME tests |
| #264 | [#243](https://github.com/07egta/NODES/pull/243) merged indexed auto-layout; [#891](https://github.com/07egta/NODES/pull/891) open for bounded selection layout | port-aware layered auto-layout, 10k graph regression/CPU benchmark, visual guides | crossing/rerouting metrics, unused/duplicate suggestions, integrated UI performance |
| #629 | [#701](https://github.com/07egta/NODES/pull/701) merged, but its wire_insert_plan/insert_on_wire and regressions are absent at this base | restore nearest visible wire card insertion; typed and cycle checks, reject occupied input, roll back partial splice | headless drag/Undo/Redo regression added but unrun; Windows validation, port-specific integration |
| #630 | main has grid snap but no alignment guides | edge/center guides for individual or multi-card selection and group label drag; Alt temporarily hides guides; grid snap unchanged | screenshot/GUI verification, optional alignment snapping (not enabled here) |

## Behavior

- Search examples: `入力:曲線 出力:数値`, `in:curve out:number length`. Exact declared port types; no implicit casting in facets. Contextual wire type checks remain in the existing rank function. Current primary output metadata is used, not a new multi-output model. Unknown type yields no candidates.
- Auto-layout now targets actual predecessor output/input alignment while retaining layer order, non-overlap, the bounded fallback and immutable edge identities. A sparse-layer regression checks a known exact alignment and card spacing. This is a heuristic, not a proven global minimum-crossing solution.
- During a drag, compare the moving selection envelope with visible, unselected cards. One line per axis, nearest within five logical points, stable tie-break. No graph mutation or extra card copies, no pairwise selected-by-all scan. Alt suppresses the visual guide only. Grid snap is unchanged.
- Drag a single card until its center is within the existing eight-point wire hit radius. Nearest visible wire is highlighted; red diagnostic for invalid insertion. A real primary release inside the canvas is required. No destructive overwrite of a connected input; existing Graph::connect checks both edges and first edit rolls back on second rejection. Invalid insertion does not change connections; ordinary card movement remains in effect. Group drag never splices. Reuses prior #701 concept without changing wire rendering, basic wire events, sockets, evaluation or serialization.
- #997 changes captured drag behavior separately. In particular, this PR does not fix preexisting final release movement issues. Resolve shared canvas hunks and verify actual gestures after integration. #884 and #954 should retain their scoring changes when merging the app palette call.

## Reproduce

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
cargo test --release --locked --bin NODES benchmark_smart_edit_10000 -- --ignored --nocapture
```

The benchmark constructs 10,000 actual graph nodes and 4,999 edges, runs 10 warmups and 100 measurements for a combined guide scan / wire hit-test (CPU only), and reports p50/p95/p99 plus port-aware auto-layout time. It is not a full frame benchmark, GPU FPS, or Windows actual GUI latency. The regression checks topology and coordinate bounds; a sparse-layer fixture checks exact expected socket alignment and non-overlap. A native egui RawInput drag regression exercises the existing EditTracker and one Undo/Redo. All tests remain unrun; crossing/packing metrics remain open.

Manual acceptance: replay single/multiple-card and group drags, edge/center matches, Alt hide/show, grid on/off, zoom and high DPI, incompatible/occupied/fixed/cyclic wire drops, wire selection tie, cancellation, hidden wires, exact release and Ctrl+Z/Redo; compare same hardware and SHA with baseline. Capture desktop screenshots. No local Rust toolchain, GitHub clone failed DNS, and no GUI; compilation, fmt, strict lint, tests, screenshots, timings and native interaction remain **unverified** at creation. Keep Draft until evidence is collected.

## Local auto-layout

The `選択：自動整列` action reuses the full layered planner on the selected induced subgraph. External inputs do not influence local depth, but all connections are preserved. Translate the planned layout to the old top-left; if a stationary card would overlap it or a coordinate would exceed the allowed range, leave the entire graph unchanged and report why. Collision lookup groups non-overlapping planned cards by column and uses binary search, rather than testing every selected card against every unselected card. A regression verifies exact positions, preserved external edges, and atomic rejection. This is not a measured GUI performance result.

Type facets also accept `input:` / `output:` and Japanese phonetic prefixes (`にゅうりょく:` / `しゅつりょく:`), with tests for kana readings of declared geometry types. A 10,000-node document regression arranges a 200-card subset, checks every untouched card and edge, and verifies storage-order determinism. These added Rust tests remain subject to exact-head CI.
