# Root canvas fold persistence (#636) / smart graph regression

## Scope and ownership

Observed main `29305e2b9b9015ac1143966cab004438eed03623` (2026-12-08 JST).
This is an explicitly stacked follow-up to #1115 at
`f48a7bb67b12ed843331c8333778fb2a38c777fa`, not another compact-card renderer.
Do not merge or close issues. The parent still requires its own CI and review.

- #264: #891 and #1154 own selected alignment, smart arrangement and safe splice.
- #406: #1007 owns Shift continuation, #1157 owns nested groups/Ctrl rewiring,
  #1212 owns cancellation; Principal remains a semantic/evaluator decision.
- #628 and compact card geometry: #1115.
- #630: #1154 owns visual guides (including group drag), Alt suppression.
- #635: #1168 owns nested Cluster canvas and breadcrumbs.
- Group folding: #1176; large-card rendering: #1194.
- #1042/#1043/#1045, native multi-port and typed search untouched.

## New implementation

The root Project stores an optional sorted set of folded node IDs. Existing
canvas rendering, hit testing, keyboard anchors, group bounds, fit and minimap
use that single source of truth rather than session state. A fold is a
document edit for dirty/undo/redo but does not trigger geometry recomputation.
A blank-canvas menu folds or expands the selection, or expands every card in
one document edit. Successful explicit deletion prunes stale IDs. Reroute cards cannot be
folded. The ID count is bounded by MAX_NODES; future IDs are rejected, stale
past IDs are tolerated until pruning. No changes to Graph, Node, evaluation,
PortProject wire representation or search. New compact metadata is omitted
when empty; old files decode as expanded. **Older binaries with
deny_unknown_fields cannot open a file containing the new nonempty field**;
expand all cards before saving a copy for such a binary. Existing tagged
PortProject embeds Project and should round-trip the display metadata without
altering its endpoint contract; fixture added, not verified yet.

Duplicate/paste creates expanded cards; the source ID state is not transferred
to a new ID. Cluster editor's definition-local view metadata is not covered:
coordinate with #1168/#1045 before extending it. Group folding is separate.
Auto-arrange still uses full card metrics pending reconciliation with #1154
and #891. Do not treat this branch as completion of all six issues.

## Verification plan

Run cargo fmt --all -- --check; cargo check --all-targets --locked;
cargo clippy --all-targets --locked -- -D warnings; cargo test --all-targets
--locked; cargo test --locked --bin NODES fold_state -- --nocapture.
Six tests cover legacy omission/roundtrip, tagged project roundtrip, actual
scalar evaluation (11 before/after), bulk selection, metadata cap and stale/future ID behavior,
deterministic 10k layout with unchanged graph inputs, 512 inverted two-column
rows (130816 straight-wire order inversions to zero), and 1k-node headless egui
compact socket hit testing, Shift selection and cross-document isolation.
An app-level EditTracker test checks dirty/undo/redo without recalculation.
The parent compact keyboard fixture is adapted to the durable state.

Windows manual acceptance: at 100/150/200% scale right-click a Number/Add card,
fold it, connect/cut a wire, save, close, reopen, undo/redo a new fold, and open
another document with the same node ID. Check ports, selection, fit, minimap,
group bounds and graph calculation. On integrated branches also exercise
Shift continuation, Ctrl rewire, Alt guides, nested group movement, and
two-level Cluster navigation. Record exact SHA, node/edge count and timings.
An ignored CPU layout benchmark records 20 samples for expanded and folded
1k/10k graphs: cargo test --release --locked --bin NODES
fold_state_benchmark_large_graph -- --ignored --nocapture. No physical desktop
tests or timings claimed. Local clone failed DNS and
cargo/rustc/rustfmt not available; CI pending until observed on exact head.

AI-generated: ChatGPT.

## Inherited CI checkpoint

Parent #1115 exact head Check [47938555262](https://github.com/07egta/NODES/actions/runs/47938555262) failed at fmt (Linux job 147045633345), so check/Clippy/tests and Windows were skipped. Applied its five exact logged rustfmt hunks in the child branch only; parent unchanged. New branch formatting and tests remain unverified. Earlier exact-head push runs were cancelled by the pull_request Check concurrency group; the PR merge tree was identical to its then-head tree. Inspect the final head separately.
