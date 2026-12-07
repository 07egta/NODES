# Experimental nodes-agent typed output tools

This is a stacked follow-up to #1162, not another MCP transport implementation.
It consumes the existing PortProject / PortEvaluator safe APIs from main and
keeps the operator edit permission and workspace revision checks.

- agent_catalog adds ordered outputs (id, label, kind) while retaining output.
- agent_port_graph lists exact authored endpoints, without transient adapters.
- agent_port_output evaluates the selected declared endpoint and returns one
  branch page (16 items). Paths retain their original unsigned integer indices,
  including empty branches. An empty tree has zero branches and a null branch.
  State distinguishes ok, error and unavailable. Unknown ports fail explicitly.
  Numbers/points contain their actual value; other values contain an explicit
  summary (kind and weight), not an exact shape or a hidden mesh approximation.
  Inspect another branch with next_branch_offset and reset item_offset to zero.
- agent_port_connect accepts a source node decimal string and numeric stable
  port ID. expected and from must be present; null means absent/disconnect.
  Revisions, compare-and-replace, type validation, cycles and safe evaluation
  policy are enforced. No-op does not advance revision.

Build the ordinary graph first with agent_edit. Once any secondary wire is
active, the tagged project alone is authoritative, and legacy graph/edit/
preview/evaluation/export operations reject explicitly instead of losing the
port. Use the typed graph/output/connect tools during this staged mode.
Removing or replacing the last secondary wire restores the ordinary graph.
The read-only output tool does not publish a cached legacy evaluation.

Limitations: the current tagged adapter is not the native ordered fan-in or
single-pass multi-output engine (#1042/#1043); dynamic ports and full geometry
serialization are not claimed. Arbitrary add/delete/set while secondary wires
are active awaits the shared typed edit API (#1033). No persistence, GUI,
transport, evaluator, or permission-policy change is intended. No changes to
the candidate parent PR; integrate the selected parent first, then this delta.

Run cargo fmt --all -- --check, cargo check --all-targets --locked,
cargo clippy --all-targets --locked -- -D warnings, cargo test --all-targets
--locked. Registry contract tests check actual tool schemas and strict
deserialization. The independent Draft 2020-12 contract script is scripts/test_agent_port_schema.py;
run it against a built nodes-agent using the development-only Python jsonschema
package. Neither the script nor Rust tests have been executed locally. Real AI
client interoperability remains unverified.
