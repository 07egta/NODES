# GH1 List Item: signed dynamic output contract

Refs #1042, #1043, #1046, #210 (partial, not closure).
This is stacked on the existing native graph PR #1117 at
`09673247367e890f9c847fe44fa79cb33782da09`, not a second graph model. Main audited:
`1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`. #1119 owns other grouped
component outputs; #1130 owns evaluator integration; #1003 owns legacy list
optimization. No changes to those kernels, UI, codecs or matching.

## Evidence

- [GH1 List Item ports](https://grasshopperdocs.com/components/grasshoppersets/listItem.html)
  documents L, integer i, Boolean W, generic output.
- [David Rutten, McNeel forum (2018)](https://discourse.mcneel.com/t/cull-specific-curves/53855/4)
  confirms additional outputs above i.
- [David Rutten, McNeel forum (2020)](https://discourse.mcneel.com/t/extract-precise-numbers-from-one-line-list/112276/4)
  confirms variable subsequent indices.
- [Item_list.gh attachment and screenshots (2020)](https://discourse.mcneel.com/t/item-list-with-numbered-output/96809)
  show positive-offset outputs. The public .gh attachment is identified but
  not executed or redistributed; no proprietary binary or code is copied.
- [AppliCraft GH1 Sets](https://www.applicraft.com/ghcp_sets/) documents default
  Wrap=true, negative wrapping and null on invalid index with Wrap=false.
- [McNeel forum, 2026-06-23, post 37](https://discourse.mcneel.com/t/flattened-list-doesnt-partition/220177/37)
  describes independent signed-offset streams, list/tree indices and
  out-of-range warning/null. Its 2/5/3 partition of A..J is independently
  represented by numbers 1..10 in the sparse branch test, not claimed as
  measured GH output.

## Contract and boundaries

For each already matched branch and each integer index j, output k selects
j+k. Wrap uses Euclidean modulo of the nonempty list size; no wrap checks
the effective index, not j in isolation. Generic values retain their type and
order, including repeated indices. Empty lists/index streams and absent scalar
settings preserve empty matched branches (existing NODES policy; GH oracle
unverified). Existing rounding is retained for representable numeric inputs;
nonrepresentable signed integer values are rejected, offset arithmetic widens
before adding. The kernel accepts already matched branches so the native
evaluator can supply the existing matching/default/transform policy.

The primary endpoint remains ID 0. NODES offset IDs are 2*k-1 for positive k
and 2*abs(k) for negative k. They are not GH GUIDs and not socket positions.
Node-local display order is -n ... -1, i, +1 ... +m; existing graph descriptors
retain built-ins-first order. Generic output descriptors use Any. The 32
extra outputs per side are a NODES limit required by the current static label
contract, not a documented GH limit. The graph API retains all wires and
surviving IDs on growth, and compare-and-replace rejects stale declarations.
The current #1117 API rejects all removals until durable endpoint retirement
exists. We explicitly propagate that rejection with no changes to wires or
declarations; do not bypass the graph API or invent deleted-wire restoration.

The current Value enum has no Null. A non-wrapped out-of-range selection
returns an explicit error for that output, preserving other valid output
streams, rather than replacing null with zero or collapsing positions. This
is a stated NODES compatibility gap: GH can preserve valid siblings and null
positions within the same stream. No claim of GH runtime parity. Cancellation,
malformed input, and resource failures reject the entire call. Precharge
logical weight before each clone, with the existing per-tree bounds and
aggregate MAX_TOTAL_WEIGHT; accounting is conservative for failed streams.

## Verification

`tests/list_item_offset_outputs.rs` uses literal independent expectations
from `tests/fixtures/list_item_offset_cases.json` and the numeric analogue
above. Covers signed offsets, wrap, negative base index with valid positive
offset, out-of-range isolation, sparse and empty branches, mixed types,
duplicate index order, growth, stable wire ordering, stale/removal rejection,
and aggregate budget. The fixture null denotes an expected NODES output
error, not a runtime Null. Tests are authored, not locally executed: cargo and
rustfmt unavailable, direct clone DNS unavailable. Use existing Check workflow
for fmt/check/strict Clippy/test on the exact candidate. No new CI workflow.

This is callable node-local code for staged PortGraph, not routable through
the ordinary canvas/evaluator yet. Remaining: #1117 retirement and model
integration, #1130 production kernel dispatch, durable save/restore and
GH versioned real execution fixture. No UI edits or issue closure.
