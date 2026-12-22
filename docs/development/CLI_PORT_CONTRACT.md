# Experimental multi-output CLI contract

Stacked follow-up to #1131 (capability catalog / port-edit). The ordinary
`catalog`, `build`, `apply`, `validate`, `evaluate`, and their JSON envelopes
remain unchanged. #1117 / #1042 and #1130 / #1043 own the native graph and
native evaluator; no native fan-in, dynamic declarations, or native single-pass
multi-output claim is made here.

```sh
nodes-cli capabilities
nodes-cli port-migrate input.morph tagged.morph
nodes-cli port-inspect tagged.morph
nodes-cli port-edit tagged.morph wires.json edited.morph
nodes-cli port-evaluate edited.morph --timeout-ms 5000
nodes-cli port-evaluate-one edited.morph 42 2 --timeout-ms 5000
```

Migration uses the legacy safe loader and existing `PortProject::from_legacy`
and atomic writer, requires a different destination, and does not evaluate.
Inspect is structural and read-only (not authorization). Output order is
declaration order; node IDs are canonical decimal strings, port IDs are u32,
and input keys are existing stable keys. Each output lists its connection
count, including zero; every wire keeps its exact source endpoint. Editing
uses the existing #1131 capability version 2 compare-and-replace request.

Evaluation requests every declared output, including unconnected outputs,
using one invocation of `PortEvaluator::evaluate_safe` (the current
adapter implementation may compute separate projections; this is not a
native grouped evaluation). It accepts tagged documents only. The existing
safe policy, validation, resource limits and cooperative cancellation apply.
No project is modified.

The success result has `outputs` in authored node and declared port order.
Each record has endpoint, kind, label, type, elapsed_ms, and status.
Successful outputs have the existing bounded data summary (counts, value
kinds, first eight preview items) plus first eight exact branch paths and
counts, including empty branches. Both preview truncation flags are explicit;
this is not a full geometry or full tree serialization. Computed/cached
counters describe the underlying evaluator including adapters, not distinct
authored nodes. For validation/lowering failures the CLI returns invalid_graph
without pretending an evaluation occurred. For evaluated failures, exit 1
and error.nodes identify failing node/port; error.port_evaluation retains
successful siblings, and cancelled outputs without results are not_evaluated.
Timeout applies to cooperative evaluation, not disk I/O or JSON formatting.
Existing legacy diagnostics are unchanged.

For one output, use `port-evaluate-one TAGGED.morph NODE_ID PORT_ID` with a
canonical decimal authored node ID and declared port ID from `port-inspect`.
It validates the complete authored graph and all wired adapters under the
same safe policy before evaluating only the selected endpoint and its upstream
dependencies. Its report contains one output; unrelated evaluation results and
errors are not reported. It does not modify the input, remove existing wires,
or relax any resource limit. When even the selected request plus the required
wired adapters exceed the lowered-graph cap, it still returns `invalid_graph`.

Contract tests: `cargo test --locked --test cli_port_contract`. The existing
Check workflow runs all targets on Linux and Windows, plus fmt/check/strict
Clippy on Linux. Tests are not claimed to pass before SHA-bound CI evidence.
