# SetWeave: sparse cyclic patterns

Base: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. Scope: the existing two-stream `SetWeave` only.

## Public GH1 contract and NODES limits

- [Grasshopper Primer, List Management / Weave](https://github.com/modelab/grasshopper-primer/blob/master/en/1-foundations/1-4/6_list-management.md): two or more streams are merged according to a pattern, with either null insertion or skipping exhausted streams.
- [Grasshopper Docs, Weave](https://grasshopperdocs.com/components/grasshoppersets/weave.html): the pattern contains integer input indices.
- [McNeel community example](https://discourse.mcneel.com/t/stream-filter-is-not-working/215897): the skip mode continues with the remaining referenced input.

NODES implements only two fixed streams and the skip mode; indices 0 and 1 are accepted exactly (including signed zero). Three or more streams, null insertion, and GH2 stop rules are not implemented here. Negative or out-of-range indices are rejected by NODES policy, not claimed as a Rhino runtime oracle.

## Coordination

- #1542 already covers port order, short repeated patterns, unequal lengths, empty and missing streams, empty and invalid patterns in its own fixture. Do not copy those cases into this PR.
- #513 and its integration #717 already fix fractional selectors and cover mixed values, saved/reloaded graphs, and explicit empty branches.
- #888, #1235 and #1539 touch the same module but do not edit the Weave loop. #1264 uses a separate test file.
- This PR does not change node specs, the evaluator, variable ports, list matching, or unrelated list nodes.

## Independent stress fixtures

The old loop traversed the full selector pattern repeatedly after a stream was exhausted. A pattern of length P with a single surviving selector and N remaining values can require O(P*N) iterations, despite the output limit. The change consumes the surviving stream directly only if the validated pattern actually selects it, preserving order and the rule that an unreferenced stream contributes nothing. Validation and output copying poll cancellation. Time complexity is O(P + A + B).

`tests/set_weave_sparse_pattern.rs` supplies eight explicit stress fixture combinations (two directions, rare selector first/last, other stream empty/two items), an unreferenced-stream boundary, invalid last selector with both streams empty, and cancellation while validating an otherwise empty operation. The poll budget is deterministic, not a timing threshold.

A separate JavaScript model of old/new loops compared every binary pattern of lengths 1–8 and both stream lengths 0–8: 41,310 matching outputs. Eight 2,048-selector / 2,048-long-stream cases exceeded 64 polls in the old model and finished in 17–18 polls in the new model, with exact expected outputs. Model results are not compiled Rust or a GH runtime measurement.

## Verification

Local Rust/Cargo/rustfmt and direct GitHub DNS were unavailable in the authoring environment. Native tests, formatting, Clippy and Windows/Linux results must be established by the exact PR-head associated Check workflow. Keep Draft; no merge.
