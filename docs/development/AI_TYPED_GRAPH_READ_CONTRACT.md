# Typed AI graph read contract audit

Pinned starting main: `ce63f51c848f4d91eea199396165a292f2e11f2d`.
The main library exports `graph_api` and `multi_port`, not `ai_read`;
the existing CLI validate/evaluate responses are summaries, not a complete live
graph query. Do not report AI endpoint support in main.

## Separation

- `tests/ai_graph_read_baseline.rs`: main's existing safe file reader and
  explicit primary-port migration; literal sparse, reordered v1 data, repeated
  reads and exact original file bytes. This does not establish an AI endpoint.
- `scripts/fixtures/ai_typed_graph_read_contract.rs`: actual unmerged #1138
  `Snapshot::ports` at `19531bb034d51d3fd1e478b7ced1d4f19ab3e8f4`.
  Five sparse authored nodes, duplicate display names, three directed links,
  same port ID on two nodes, distinct X/Z endpoints on one node, stored numeric
  fallbacks vs effective evaluated numbers, parameter pagination, disconnected
  node, missing node/port and stale revision. Repeat successful and rejected
  queries and compare full returned rows, document, encoded bytes, lease,
  initial history flags and original evaluation results.
- #1747 uses legacy shape/selection inspection and a GUI comparator. #1138's
  existing unit/integration tests include a single Point's multi-output read;
  this fixture focuses on cross-node typed wires and actual stored parameters.
  #1733/#1746 test numeric edit/parameter readback; #1122/#809 own transport.
  No production source, writing API, evaluator, codec or existing workflow edits.

## Reproduction

On main-based audit branch: `cargo test --locked --test ai_graph_read_baseline`.
Existing Check discovers this test through `cargo test --all-targets --locked`;
its normal PR checkout is the merge SHA, not necessarily the head SHA.
The dedicated matrix checks out the exact PR head and pinned #1138 separately,
copies only the independent candidate fixture into the candidate's untracked
test tree, and runs it under Linux and Windows; it verifies both checkout SHAs
and checks that the candidate tracked source was not changed. The candidate
does not become a dependency of main. A pass does not verify live GUI, MCP,
authorization, concurrent reads or arbitrary external clients. History flags
are from an initially empty experimental PortSession, not normal GUI history.

No local Cargo/Rust toolchain was available and direct Git clone failed DNS.
Do not treat authored assertions as observed passing results. Record exact
audit head and candidate SHA, Actions run state/conclusion, and jobs in PR
conversation. Keep Draft; do not merge.
