# Typed search and endpoint compatibility audit (#1402, #626, #32, #629)

Base inspected: `29305e2b9b9015ac1143966cab004438eed03623`. This is an independent regression contribution, not a second implementation of the in-flight palette/canvas/IME changes.

## Existing work and observed CI

| PR | Exact observed head | Check at inspection |
| --- | --- | --- |
| #1325 IME | c794e2b14140912805227966d3b4f1fd0a81f379 | [failure](https://github.com/07egta/NODES/actions/runs/47946130344) |
| #1154 facets/insertion | b9d2dd199bc8807bd0ff7f97c51460ab5bd91187 | [failure](https://github.com/07egta/NODES/actions/runs/47844540758) |
| #884 wire-drop palette | fd4e8c99ef93eb3f6a560913edefcb3be5f66cde | [success](https://github.com/07egta/NODES/actions/runs/47679872878) |
| #954 search index | c376d70a36f4d151069e1f617ee34f96400d60d4 | [success](https://github.com/07egta/NODES/actions/runs/47843872165) |
| #1117 PortGraph | 09673247367e890f9c847fe44fa79cb33782da09 | [failure](https://github.com/07egta/NODES/actions/runs/47938361373) |
| #1119 standard outputs | 293c4e4f34177474384d64fab5f36b9f730dd38c | [failure](https://github.com/07egta/NODES/actions/runs/47938938045) |

These are historical observations of the named PR heads, not validation of their combination or this branch. #1329 is a separate units issue, not a pull request. #1204 owns command palette indexing and #1212 owns gesture cancellation; neither is changed here.

## Source findings and integration gates

- #1154's type facet evaluates `spec.output == type` only. A Point's X/Y/Z are numeric secondary outputs in the tagged contract. Once those outputs are routable on the ordinary canvas, an output facet must check the actual declared output descriptors and preserve the chosen PortRef, not pretend the primary Point output is Number. In the current ordinary canvas they are not routable; do not advertise otherwise.
- #884 ranks destination ports with `DataType::accepts` and calls Graph::connect. The source type supplied to the palette must come from the selected output endpoint, not merely the kind's primary output. Its shared app.rs palette hunk intersects the #1325 IME confirmation region; integrate committed-text updates before selection logic. Keep explicit cancellation and one history edit.
- `DataType::accepts` treats Any as permissive and Geometry/DisplayGeometry as broad bidirectional declarations. That is not a lossless conversion guarantee. E.g. Curve -> Reroute(Any) -> Add can pass declaration validation but must fail numerical evaluation; do not claim a converted value. Keep unknown/unresolved types distinct in candidate UI. Explicit conversions and units require their own contract.
- #1154's insertion planner/commit uses legacy Graph NodeId and input key; tagged endpoints require comparison of complete PortRef and all edits to be committed together. A changed source port on the same node must invalidate a pending insertion. Existing #1212 cancellation tests should be replayed after integration.
- Current DataType does not have separate Integer, Vector or Plane variants. Integer parameter metadata and Point-based vector/plane representations are not proof of separate GH types, units or data conversion support. GH1/GH2 live comparison, multi-input ordering, actual multi-output GUI and unit conversion remain unverified. Do not close the four issues from these fixtures.

## Fixtures

`src/search_port_contract_tests.rs` is registered only in the desktop test binary. It calls the real existing rank and connection/evaluator APIs. Its 12 x 12 declaration matrix uses explicit expected values, not the implementation as the oracle; it compares the candidate set for all library nodes and all 12 source types. The query corpus uses explicit expected nodes. The tagged fixture checks numeric XYZ vs primary Point, stale same-node port, unknown port, exact no-op, serialized atomic rejection, sibling input preservation, staged two-edge insertion and numeric evaluation with reordered requests. The staged insertion is a test transaction, NOT a new production canvas implementation. The wildcard fixture distinguishes static acceptance from actual runtime numeric conversion.

Run from the checked-out exact head:

```sh
cargo fmt --all -- --check
cargo test --locked --bin NODES search_port_contract_tests -- --nocapture
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

After integrating the independently owned PRs, use the usual desktop UI on Windows and Linux: verify exact text search and input/output facets, drag from each output of Point separately, distinguish source port while selecting an Add input, type mismatch and unknown type with localized reasons, cancel via Esc and IME confirmation, insertion into a single wire with a second unaffected wire, and single-step undo/redo. Record actual GUI screenshots and exact SHA. This test-only change has no GUI screenshot or latency measurement; it does not claim GUI behavior or new GH compatibility.

Local cargo/rustc/rustfmt unavailable and git clone DNS unavailable at inspection. The fixtures are authored and source-reviewed, not locally compiled or executed. The existing Check workflow runs all targets and Linux then Windows; the push on a develop/** branch permits exact-head checkout independently of a PR merge ref. Keep Draft, do not merge.
