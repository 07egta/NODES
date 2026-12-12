# Graph Debugger / グラフデバッガー

Refs #265, #624, #633, #694.

## How to use

- Open the existing 診断と処理時間 window and select exactly one node. Expand
  選択ノードの検査 to see the adopted result, declared output type, measured time,
  cache state, raw input-source data, and direct downstream wires.
- The existing root failure list, navigation, paging, and input-check logic remain
  authoritative. The existing dependency profile describes a measured path, not
  CPU utilization or a parallel wall-clock estimate.
- The diagnostic gradient maps the first item of the first branch, if it is a
  finite number, from blue to red in linear-light sRGB. Endpoints clamp; reversed
  and non-finite ranges are invalid. This is a **display-only RGB triplet** in the
  inspector, not a new serializable Value variant. PR #895 handles graph color
  encoding, gradient nodes and their interoperability; do not duplicate it here.
- Expand データレコーダー and enable recording. Each adopted, current,
  non-cancelled evaluation contributes at most one finite number from the first
  item of the first branch. Consecutive identical bit patterns are suppressed;
  signed zero is retained. Missing/error/empty/non-numeric results are skipped.
  No hidden re-evaluation, per-frame duplicate samples or geometry references.
  Choose 64/256/1024 samples; oldest samples are evicted before insertion.
  Reset clears the local list. Changing selection or replacing the document
  discards the recording. It is neither persisted nor exported.
- Hold plain P over a node card on the canvas while the 3D panel is visible.
  Release P, leave the card, or lose focus to restore the ordinary preview.
  The preview is temporary, uses only current cached geometry and does not
  affect selection, saved preview flags, or geometry evaluation. Oversized
  trees and non-geometric or unavailable outputs retain the regular preview.
  The structural clone is capped at 256 branches, 4096 items, and 64 path
  components per branch. The ordinary renderer and its geometry limits remain
  in force. The temporary cache is separate and discarded on release.

## Scope and limitations

The evaluator, history, persistence codec, renderer, and node catalog are
unchanged. Existing PR #858 owns severity filters and the warning/problem list;
existing PR #895 owns actual color-producing nodes. Existing PR #937 owns cache
accounting. This PR adds UI-only selection inspection, a local numeric recorder,
and transient preview; it is deliberately not a complete closure of those issues.

The current main exposes one primary result per node. Actual per-output port
inspection awaits the multi-output evaluation contract. Raw input previews do
not pretend to be transformed/evaluated arguments; direct wire inspection
excludes hidden remote links and cluster internals. Per-node memory/transfer
counters, execution-step controls, diagnostic export, and a graph Data Recorder
node are not implemented here.

## Verification

Tests cover serial deduplication, eviction, reset, stale samples, oversized
trees, non-finite color ranges, independent color endpoints/midpoint, and a
headless inspection frame. Run the repository's normal fmt, check, strict
Clippy and test CI on the PR head; validate the P key with an actual 3D viewport
and the problems panel with a large graph. Numeric history stores at most
1024 f64 values (8192 bytes of scalar payload), plus fixed container overhead;
this is a design bound, not measured whole-process memory.

### Bounded inspection follow-up

The debugger now shows at most 32 branches, 100 total values, eight values per
branch and 64 path components. Full geometry/G-code formatting and interactive
B-rep inspection are excluded from this diagnostic view; use the existing
Values viewer for full access. For more than 4096 branches the total item count
is explicitly not collected. Input and downstream links are capped at 64.

A failed selected node links to the existing report's upstream cause candidates.
The explicit JSON copy action exports only selected-node diagnostic metadata,
limited input links, bounded error text, timing and output counts. It does not
serialize raw values, geometry or the entire graph, write a file, or send data.
Error messages may include local details; review the clipboard before sharing.
Two additional tests cover large branch counts/path truncation and export
status/error bounds. These tests require same-head CI verification.

Direct downstream links are now scanned once per adopted evaluation and selected
node, not on every visible frame. The cache keeps at most 64 node IDs and an
exact count, invalidates on stale/new evaluation or selection changes, and never
owns geometry. Closing the 3D workspace also discards its transient preview
cache. Two further tests cover 1000 downstream nodes (including duplicate input
wires), cache invalidation and selected-node upstream-root export. The JSON
error record now explicitly identifies truncated text. These are authored tests,
not measured runtime or verified CI results.
